import Foundation
import SimCore

/// RASTER-Pfad des Wassers (`RenderFrame.water`): Zubringer, Seen und der Nass-Saum unter den
/// Fluss-Bändern. Das übrige Wasser tragen die Bänder (`RiverRibbonRenderer`); die Grenze ist
/// die Wassersäule `WaterRender.lakeRawWetDepth`. Alle Schwellen stehen in
/// `SimCore.WaterRender`.
final class WaterFieldRenderer {
    /// Blur-Pässe des FLUSS-Kanals: einer, ein zweiter verbreiterte auch den Kern dünner
    /// Läufe.
    static let streamBlurPasses = 1
    /// Blur-Pässe des SEE-Kanals: zwei, das Gate muss den seichten Ufersaum überdecken, sonst
    /// schneidet es die Uferkontur ab. Der Überstand aufs Trockene ist unsichtbar, dort ist
    /// die Wassersäule 0.
    static let lakeBlurPasses = 2

    /// Prüft die Längen der Felder, die `flowDetailField` und `bytes` über rohe Zeiger
    /// lesen: nil = alle stimmig, sonst die Meldung. Bei einem Fehler bricht der
    /// Debug-Build ab (`assertionFailure`), der Release-Build liefert ein leeres Feld:
    /// ein Absturz mitten im Frame wäre der größere Schaden. Die Prüfung selbst trappt
    /// nicht, damit ein Test sie fahren kann.
    static func fieldSizeMismatchDetail(n: Int, cnt: Int,
                                        fieldCounts: [(name: String, count: Int)]) -> String? {
        guard fieldCounts.contains(where: { $0.count != cnt }) else { return nil }
        let fields = fieldCounts.map { "\($0.name)=\($0.count)" }.joined(separator: ", ")
        return "Feldgrößen-Mismatch: n=\(n), cnt=\(cnt), \(fields)"
    }

    // Arbeitspuffer der Vollbild-Pässe, über die Frames wiederverwendet.
    private var waterStream: [Double] = []
    private var waterWiden: [Double] = []
    private var waterLake: [Double] = []
    private var waterBlur: [Double] = []
    private var waterRawWet: [Bool] = []
    private var waterMask: [Bool] = []
    private var waterComponentFade: [Double] = []
    private var waterSeen: [Bool] = []
    private var waterMDX: [Double] = []
    private var waterMDZ: [Double] = []
    private var waterStamp: [Bool] = []
    private var waterCapped: [Bool] = []
    private var waterBytes: [UInt8] = []
    private var waterComponent: [Int] = []
    private var waterStack: [Int] = []
    /// Abfluss der sichtbaren Bänder je Zentrumslinien-Zelle — für die
    /// Bank-Schranke des Raster-Flusses (`WaterRender.rasterBarBandReachCells`).
    private var waterBandQ: [Double] = []
    /// Fluss-Intensität je Zelle eines Abzweigs (0 = keiner): der Lauf hat ein
    /// Band verlassen und kehrt nicht zu ihm zurück
    /// (`WaterRender.departureMaxCells`).
    private(set) var waterDeparture: [Double] = []
    /// Abzweig-Zellen, deren Weg im Meer endet (s. Kohärenz-Gate).
    private var waterDepartureOpen: [Bool] = []
    private var waterDeparturePath: [Int] = []
    /// Wo die Kontinuitäts-Kette an einem Tümpel-Rand endete (Zelle und
    /// Intensität dort) — für die Fortsetzung durch nasse Wiese.
    private var waterPondEntries: [(cell: Int, value: Double)] = []
    /// Nasse Wiese des letzten `bytes`-Laufs: Zellen kleiner See-Komponenten, die das Raster
    /// NICHT als Wasser malt (`WaterRender.isWetMeadow`). Material und Schutzmaske lesen sie;
    /// leer bis zum ersten Lauf.
    private(set) var wetMeadow: [Bool] = []
    // R8-Ausgabepuffer des Abfluss-Felds, wiederverwendet.
    private var flowDetail: [UInt8] = []

    /// Log-normierte MFD-Abflussdichte unterhalb der Sichtbarkeits-Schwelle des Wassers
    /// (`RenderFrame.flowDetail`). Der Renderer hält damit steile Rinnen (Lawinenbahnen) frei
    /// von Wald. Kalibrierung: `WaterRender.flowDetailIntensity`.
    func flowDetailField(_ terrain: Terrain) -> [UInt8] {
        let n = terrain.cfg.n
        // Leeres Terrain: leeres Feld.
        guard n > 0 else { return [] }
        let cnt = n * n
        let h = terrain.h, area = terrain.areaMFD
        if let mismatch = Self.fieldSizeMismatchDetail(
            n: n, cnt: cnt, fieldCounts: [("h", h.count), ("areaMFD", area.count)]) {
            assertionFailure(mismatch)
            return []
        }
        let sea = terrain.cfg.sea
        let cellArea = terrain.cfg.cellSize * terrain.cfg.cellSize
        let creek = terrain.cfg.renderMinCells
        if flowDetail.count != cnt { flowDetail = [UInt8](repeating: 0, count: cnt) }
        var out: [UInt8] = []; swap(&out, &flowDetail)
        defer { swap(&out, &flowDetail) }
        // Ohne Zellfläche wäre `pa[k] / 0` unendlich und jede Landzelle voll ausgesteuert.
        guard cellArea > 0, cellArea.isFinite else {
            out.withUnsafeMutableBufferPointer { $0.baseAddress!.update(repeating: 0, count: cnt) }
            return out
        }
        out.withUnsafeMutableBufferPointer { ob in
        h.withUnsafeBufferPointer { hb in area.withUnsafeBufferPointer { ab in
            let po = ob.baseAddress!, ph = hb.baseAddress!, pa = ab.baseAddress!
            parallelChunks(cnt) { lo, hi in
                for k in lo..<hi {
                    guard ph[k] > sea else { po[k] = 0; continue }
                    let v = WaterRender.flowDetailIntensity(
                        dischargeCells: pa[k] / cellArea, creekCells: creek)
                    po[k] = UInt8(v * 255.0 + 0.5)
                }
            }
        }}}
        return out
    }

    /// Kontinuierliches Wasser-Feld als RGBA8-Puffer (n×n). Kanäle:
    ///   R = Fluss-Intensität (Stream-Map: log-skalierter, dilatierter Abfluss)
    ///   G = See-GATE (wo Seen sichtbar sind: Komponenten-Fade, geblurt — die
    ///       Ufer-KONTUR und die Tiefe zeichnet der Renderer aus
    ///       waterLevel − h, Issue #32)
    ///   B,A = Fließrichtung (aus dem Empfänger, kodiert *0.5+0.5)
    ///
    /// Mäander-Hauptläufe und Altarme tragen die Bänder, dieses Feld führt sie nur als
    /// Nass-Saum. `bandChannelFlags` (`RiverRibbonRenderer`) sagt je Kanal, ob er wirklich
    /// ein Band bekam: Nur dann stempelt er Saum und Raster-Deckel, alle anderen malt das
    /// D8/MFD-Raster wie die Zubringer. `blurred: false` lässt für die Wächter die Glättung
    /// am Ende weg.
    func bytes(_ terrain: Terrain, bandChannelFlags: [Bool], bandCoverage: [Double],
               bandOwner: [Int32] = [], blurred: Bool = true) -> [UInt8] {
        let n = terrain.cfg.n
        // Leeres Terrain: leeres Feld.
        guard n > 0 else { return [] }
        let cnt = n * n
        let h = terrain.h, hf = terrain.waterLevel, area = terrain.areaMFD, rec = terrain.receiver
        if let mismatch = Self.fieldSizeMismatchDetail(
            n: n, cnt: cnt,
            fieldCounts: [("h", h.count), ("waterLevel", hf.count),
                     ("areaMFD", area.count), ("receiver", rec.count),
                     ("streamMap", terrain.streamMap.count)]) {
            assertionFailure(mismatch)
            return []
        }
        let sea = terrain.cfg.sea
        let cellArea = terrain.cfg.cellSize * terrain.cfg.cellSize
        let creek = terrain.cfg.renderMinCells // Render-Schwelle sichtbarer Läufe — ENTKOPPELT vom Braid-Physik-Gate (braidMinCells): 30→120→280 erhöht (User: „zu viele Flüsse"), die Braiding-Physik behält ihr eigenes Gate. Die Mäander-Hauptläufe kommen ohnehin direkt aus den Zentrumslinien.
        // `areaMFD` ist stetig: Läufe gleiten statt zu springen und teilen sich um Bänke.
        // See-Nässe aus dem ratenbegrenzten `waterLevel` statt `hf`, sonst flackerte sie mit
        // jedem `hf`-Sprung.

        // Diese drei beschreibt der Lauf vollständig, bevor er sie liest; alle
        // anderen Felder setzt `refill` zurück und legt sie dabei passend an.
        if waterBlur.count != cnt {
            waterBlur = [Double](repeating: 0, count: cnt)
            waterMask = [Bool](repeating: false, count: cnt)
            waterBytes = [UInt8](repeating: 0, count: cnt * 4)
        }

        // Lokale Variablen halten die Hot-Loops schnell, das Tauschen spart die Allokation.
        var sd: [Double] = []; swap(&sd, &waterStream)
        var b: [Double] = []; swap(&b, &waterWiden)
        var lk: [Double] = []; swap(&lk, &waterLake)
        var blur: [Double] = []; swap(&blur, &waterBlur)
        var rawWet: [Bool] = []; swap(&rawWet, &waterRawWet)
        var mask: [Bool] = []; swap(&mask, &waterMask)
        var componentFade: [Double] = []; swap(&componentFade, &waterComponentFade)
        var seen: [Bool] = []; swap(&seen, &waterSeen)
        var mdx: [Double] = []; swap(&mdx, &waterMDX)
        var mdz: [Double] = []; swap(&mdz, &waterMDZ)
        var mstamp: [Bool] = []; swap(&mstamp, &waterStamp)
        var capped: [Bool] = []; swap(&capped, &waterCapped)
        var out: [UInt8] = []; swap(&out, &waterBytes)
        defer {
            swap(&sd, &waterStream); swap(&b, &waterWiden)
            swap(&lk, &waterLake); swap(&blur, &waterBlur)
            swap(&rawWet, &waterRawWet); swap(&mask, &waterMask)
            swap(&componentFade, &waterComponentFade); swap(&seen, &waterSeen)
            swap(&mdx, &waterMDX); swap(&mdz, &waterMDZ)
            swap(&mstamp, &waterStamp); swap(&capped, &waterCapped)
            swap(&out, &waterBytes)
        }

        refill(&sd, with: 0, count: cnt)
        // Gemalt wird, wo die Stream-Map (zeitgemittelte Tropfen-Pfade) Wasser zeigt; die
        // Intensität folgt log(Einzugsgebiet) aus `areaMFD`, und nur kräftige Zellen
        // verbreitern sich (`RiverWidening`). Die Abflussfläche allein malte flächigen Wash
        // auf frisch entwässerte Ebenen. Unter Seen deckt die Seefläche.
        let smap = terrain.streamMap
        // Größte Band-Deckung im Quadrat ±Abstand um jede Zelle: Das Abfluss-Vertrauen gilt
        // nur in Band-Lücken (`WaterRender.ribbonTrustBandClearanceCells`). `blur` und `b`
        // sind hier nur Zwischenspeicher. Ohne gebautes Band bleibt das Feld 0, das Vertrauen
        // gilt dann überall.
        let clearance = WaterRender.ribbonTrustBandClearanceCells
        let bandNearby = bandCoverage.count == cnt
        refill(&b, with: 0, count: cnt)
        if bandNearby {
            maxFilter(bandCoverage, radius: clearance, n: n, rows: &blur, into: &b)
        }
        // ABZWEIGE: Gürtel-Linie und D8-Netz koppeln nur im Takt `meanderBeltCouplingYears`.
        // Dazwischen kann der D8-Lauf ein Band verlassen und woanders weiterfließen, und
        // niemand trüge dort das Wasser: Dem Vertrauen fehlt der Abfluss, der Kette die
        // Quelle, und die Bank-Schranke nähme den Lauf als Abkürzung weg.
        //
        // Ein Abzweig ist der D8-Pfad ab dem Verlassen des Bands, bis er im offenen Wasser
        // endet, ein ANDERES Fluss-Band erreicht oder nach `departureMaxCells` die Kette
        // übernimmt. Kehrt er zum selben Band zurück (`RiverRibbonRenderer.bandOwner`), ist
        // er die Abkürzung über die Bank. Abzweig-Zellen malt das Raster wie einen getrackten
        // Lauf.
        refill(&waterDeparture, with: 0, count: cnt)
        refill(&waterDepartureOpen, with: false, count: cnt)
        let d8Area = terrain.area
        if bandNearby && cellArea > 0 && cellArea.isFinite && d8Area.count == cnt {
            let inBand = WaterRender.rasterBarBandCoverage
            let maxSteps = WaterRender.departureMaxCells
            let owned = bandOwner.count == cnt
            // Fluss-Band, das um `k` (±1) am stärksten deckt; −1 = keins,
            // Delta, Altarm oder versiegender Arm.
            func ownerNear(_ k: Int) -> Int32 {
                guard owned else { return -1 }
                let i = k % n, j = k / n
                var best = -1.0, who: Int32 = -1
                for jj in max(0, j - clearance)...min(n - 1, j + clearance) {
                    for ii in max(0, i - clearance)...min(n - 1, i + clearance) where bandCoverage[jj * n + ii] > best {
                        best = bandCoverage[jj * n + ii]; who = bandOwner[jj * n + ii]
                    }
                }
                return who
            }
            b.withUnsafeBufferPointer { nb in
            waterDeparture.withUnsafeMutableBufferPointer { db in
            waterDepartureOpen.withUnsafeMutableBufferPointer { ob in
                let pnear = nb.baseAddress!, pd = db.baseAddress!, popen = ob.baseAddress!
                for k in 0..<cnt where pnear[k] >= inBand && h[k] > sea {
                    let r = Int(rec[k])
                    guard r >= 0, r < cnt, pnear[r] < inBand, h[r] > sea, pd[r] == 0,
                          d8Area[r] / cellArea >= creek else { continue }
                    waterDeparturePath.removeAll(keepingCapacity: true)
                    // Die Austrittszelle selbst noch mit, damit der Abzweig an die Bandkante
                    // anschließt.
                    if bandCoverage[k] < WaterRender.departureEdgeCoverage { waterDeparturePath.append(k) }
                    let from = ownerNear(k)
                    var x = r, returned = false, open = false
                    while waterDeparturePath.count < maxSteps {
                        waterDeparturePath.append(x)
                        let nx = Int(rec[x])
                        // Senke, Meer oder See: der Lauf endet im offenen Wasser.
                        if nx < 0 || nx >= cnt || h[nx] <= sea
                            || hf[nx] - h[nx] > WaterRender.lakeRawWetDepth {
                            // Ins Meer: Es gehört nicht zur Kohärenz-Maske, der Abzweig
                            // bleibt eine eigene Komponente (s. Gate unten). Ein See gehört
                            // dazu und trägt ihn.
                            open = nx >= 0 && nx < cnt && h[nx] <= sea
                            // Auch der letzte Schritt braucht seine Brücke (s. unten), sonst
                            // hängt der Abzweig nur über Eck am See.
                            if nx >= 0 && nx < cnt { waterDeparturePath.append(nx) }
                            break
                        }
                        if pd[nx] > 0 { break }   // trifft einen Abzweig: ebenfalls einer
                        if pnear[nx] >= inBand {
                            // Zurück zum selben Band oder zu einem ohne Kanal (Delta): die
                            // Abkürzung. Ein ANDERES Fluss-Band: ein Abzweig.
                            let to = ownerNear(nx)
                            returned = !owned || from < 0 || to < 0 || to == from
                            break
                        }
                        x = nx
                    }
                    if returned { continue }
                    // Intensität wie ein getrackter Lauf. Ein Diagonalschritt bekommt eine
                    // Brückenzelle (die tiefere der beiden Ecken): Die Kohärenz-Maske zählt
                    // 4er-Nachbarn, der Faden zerfiele sonst in Ein-Zell-Stücke unter dem
                    // Gate.
                    var previous = -1
                    for c in waterDeparturePath {
                        let v = WaterRender.streamIntensity(dischargeCells: d8Area[c] / cellArea,
                                                            creekCells: creek)
                        // Die Wasserzelle am Ende malt der See-Kanal bzw. das Meer.
                        let water = h[c] <= sea || hf[c] - h[c] > WaterRender.lakeRawWetDepth
                        if !water { pd[c] = max(pd[c], v) }
                        if open && !water { popen[c] = true }
                        if previous >= 0, previous % n != c % n, previous / n != c / n {
                            let a = (previous / n) * n + c % n, b2 = (c / n) * n + previous % n
                            let bridge = h[a] <= h[b2] ? a : b2
                            pd[bridge] = max(pd[bridge], v)
                            if open { popen[bridge] = true }
                        }
                        previous = c
                    }
                }
            }}}
        }
        // Ohne Zellfläche wäre `pa[k] / 0` unendlich und jede Stream-Map-Zelle voll
        // ausgesteuert.
        if cellArea > 0, cellArea.isFinite {
            // Per-Zelle unabhängig → parallel (bit-identisch zur sequenziellen Schleife).
            sd.withUnsafeMutableBufferPointer { sdb in
            h.withUnsafeBufferPointer { hb in hf.withUnsafeBufferPointer { hfb in
            area.withUnsafeBufferPointer { ab in smap.withUnsafeBufferPointer { smb in
            b.withUnsafeBufferPointer { nb in
            waterDeparture.withUnsafeBufferPointer { db in
                let psd = sdb.baseAddress!, ph = hb.baseAddress!, phf = hfb.baseAddress!
                let pa = ab.baseAddress!, psm = smb.baseAddress!, pnear = nb.baseAddress!
                let pdep = db.baseAddress!
                parallelChunks(cnt) { lo, hi in
                    for k in lo..<hi where phf[k] > sea && ph[k] > sea
                                           && phf[k] - ph[k] <= WaterRender.streamPondTolerance {
                        // Ein Abzweig (s. oben) ist Wasser wie ein getrackter Lauf.
                        psd[k] = pdep[k]
                        let cu = pa[k] / cellArea
                        if cu < creek { continue }
                        // Abfluss-Vertrauen wie im Band: Ein großer D8-Lauf ist Wasser, auch
                        // wo die Stream-Map ihn nicht trackt. Nur in den LÜCKEN des Bands,
                        // daneben malte es die D8-Treppe als zweites Wasser.
                        let trust = WaterRender.ribbonTrust(dischargeCells: cu, referenceCells: creek)
                            * (1 - min(1, pnear[k]))
                        let m = max(WaterRender.trackMask(streamMap: psm[k]), trust)
                        if m <= 0 { continue }
                        psd[k] = max(pdep[k], WaterRender.streamIntensity(dischargeCells: cu, creekCells: creek)
                            * WaterRender.trackWeight(mask: m))
                    }
                }
            }}}}}}}
        }
        // KONTINUITÄT: Die Intensität läuft dem D8-Empfänger entlang bergab, eine Zelle
        // breit, mit leichtem Abfall bis auf `WaterRender.continuityFloor`; ohne sie
        // zerfielen gealterte Läufe an den Lücken der Track-Maske in Punktketten. Die Kette
        // endet am offenen Wasser oder an einer stärker gemalten Zelle. Quellen UNTER dem
        // Boden propagieren nicht, sonst würde aus Speckle ein langer Faden.
        //
        // Am Tümpel-Rand merkt sie sich Zelle und Wert: Ob er nasse Wiese ist und der Bach
        // durch ihn weiterläuft, steht erst nach den Komponenten unten fest.
        waterPondEntries.removeAll(keepingCapacity: true)
        for start in 0..<(n * n) where sd[start] > WaterRender.continuityFloor {
            var val = max(sd[start] - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
            var r = rec[start]
            while r >= 0 && r < cnt {
                let ri = Int(r)
                if sd[ri] >= val { break }   // Kette ab hier schon (stärker) gemalt
                // Offenes Wasser erreicht: ab hier malen See-Kanal bzw. Meer.
                if h[ri] <= sea { break }
                if hf[ri] - h[ri] > WaterRender.lakeRawWetDepth {
                    waterPondEntries.append((cell: ri, value: val))
                    break
                }
                sd[ri] = val
                val = max(val - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
                r = rec[ri]
            }
        }
        // Nur kräftige Läufe verbreitern: Bäche bleiben fadendünn (1 Zelle).
        RiverWidening.widen(sd, into: &b, h: h, hf: hf, receiver: rec, n: n)
        swap(&sd, &b)

        // KORRIDOR unter den Bändern: Ihr Wasser tragen sie selbst, dieses Feld stempelt dort
        // nur SAUM-Intensität unter der Wasser-Schwelle `riverMaskLo`. Das Band liegt so in
        // einem weichen Nass-Saum statt an einer harten Kante.
        let haloIntensity = WaterRender.ribbonHaloIntensity
        refill(&mdx, with: 0, count: cnt)
        refill(&mdz, with: 0, count: cnt)
        refill(&mstamp, with: false, count: cnt)
        // Stempelt den Saum um eine Rasterposition. `mstamp` ist zugleich die Maske des
        // Raster-Deckels unten.
        func stampCorridor(cx: Int, cy: Int, rad: Int, dirX: Double, dirZ: Double) {
            let jLo = max(0, cy - rad), jHi = min(n - 1, cy + rad)
            let iLo = max(0, cx - rad), iHi = min(n - 1, cx + rad)
            if jLo > jHi || iLo > iHi { return }
            for jj in jLo...jHi {
                for ii in iLo...iHi {
                    let dd = (ii - cx) * (ii - cx) + (jj - cy) * (jj - cy)
                    if dd > rad * rad { continue }
                    let kk = jj * n + ii
                    // Nicht unter die Meeresoberfläche: Dort ist die Wassersäule 0 und der
                    // Ufer-Saum voll eingeschaltet, vor jeder Mündung läge eine helle
                    // Sandplatte auf dem Meeresgrund.
                    if h[kk] <= sea { continue }
                    // Mit der Stream-Map gewichtet: Wo dem Bett kein Wasser folgt, verblasst
                    // der Stempel.
                    let mM = WaterRender.corridorMask(streamMap: smap[kk])
                    let iM = haloIntensity * WaterRender.corridorWeight(mask: mM)
                    if sd[kk] < iM { sd[kk] = iM }
                    mstamp[kk] = true; mdx[kk] = dirX; mdz[kk] = dirZ
                }
            }
        }
        for (chIndex, ch) in terrain.meander.channels.enumerated() {
            let nodes = ch.nodes
            if nodes.count < 2 { continue }
            // Dieselben Knoten wie das Band: ohne langes Endsegment und ohne Haarnadeln,
            // sonst läge der Saum als gerade dunkle Linie daneben.
            let keep = hairpinFreeIndices(nodes, count: renderNodeCount(nodes))
            // Unvollständiger oder nicht-endlicher Abfluss und extreme Koordinaten:
            // überspringen statt trappen.
            guard ch.discharge.count >= nodes.count else { continue }
            guard !nodes.contains(where: {
                !$0.x.isFinite || !$0.z.isFinite || abs($0.x) > 1e9 || abs($0.z) > 1e9
            }) else { continue }
            guard !ch.discharge.prefix(nodes.count).contains(where: { !$0.isFinite || abs($0) > 1e9 }) else { continue }
            // Saum und Raster-Deckel nur unter einem ECHTEN Band. Kanäle ohne Band malt das
            // Raster oben; gestempelt läge schon der Boden von `corridorWeight` über der
            // Wasser-Schwelle und malte in frischen Welten jede Linie als blaue Splitter.
            // Ohne Eintrag (Aufruf ohne Band-Bau, nur Tests) gilt der Saum.
            guard chIndex >= bandChannelFlags.count || bandChannelFlags[chIndex] else { continue }
            for k in 0..<(keep.count - 1) {
                let i = keep[k], i1 = keep[k + 1]
                let ax = nodes[i].x, az = nodes[i].z, bx = nodes[i1].x, bz = nodes[i1].z
                let q = 0.5 * (ch.discharge[i] + ch.discharge[i1])   // Abfluss (Zellen) am Segment
                // Gemalt wird erst ab der Render-Schwelle; Mäander-Läufe gibt es schon ab
                // `meanderMinCells`.
                if q < creek { continue }
                // Band-Halbbreite + Rand, damit der Saum das Band ganz umfasst.
                let rad = Int((ribbonHalfWidthCells(q, cfg: terrain.cfg)
                               + WaterRender.ribbonHaloMarginCells).rounded())
                var tx = bx - ax, tz = bz - az
                let tl = (tx * tx + tz * tz).squareRoot(); if tl > 1e-6 { tx /= tl; tz /= tl }
                let steps = max(1, Int(tl.rounded()))
                for s in 0...steps {
                    let t = Double(s) / Double(steps)
                    let cx = Int((ax + (bx - ax) * t).rounded()), cy = Int((az + (bz - az) * t).rounded())
                    stampCorridor(cx: cx, cy: cy, rad: rad, dirX: tx, dirZ: tz)
                }
            }
            // MÜNDUNGS-KORRIDOR: Das Band läuft über die Zentrumslinie hinaus ins Wasser, der
            // Saum auch.
            let last = nodes[keep[keep.count - 1]]
            let q = ch.discharge[keep[keep.count - 1]]
            if q >= creek {
                let rad = Int((ribbonHalfWidthCells(q, cfg: terrain.cfg)
                               + WaterRender.ribbonHaloMarginCells).rounded())
                var previousX = last.x, previousZ = last.z
                let prior = nodes[keep[max(0, keep.count - 2)]]
                for point in mouthPath(terrain, fromX: last.x, fromZ: last.z,
                                       dirX: last.x - prior.x, dirZ: last.z - prior.z) {
                    var dirX = point.x - previousX, dirZ = point.z - previousZ
                    let dl = (dirX * dirX + dirZ * dirZ).squareRoot()
                    if dl > 1e-6 { dirX /= dl; dirZ /= dl }
                    stampCorridor(cx: Int(point.x.rounded()), cy: Int(point.z.rounded()),
                                  rad: rad, dirX: dirX, dirZ: dirZ)
                    previousX = point.x; previousZ = point.z
                }
            }
        }
        // Nass-Saum der ALTARME: Ihr Wasser malt im Flachwasser das Band
        // (`lakeHandoverFade`). Ist einer tiefer als `lakeRawWetDepth` gefüllt, IST er ein
        // kleiner See und bleibt in `rawWet`, eine Ausnahme dort machte gerade die tiefen
        // Altarme unsichtbar. Die Auswahl der Schleifen teilen alle Leser (`oxbowNodeRange`).
        // Gestempelt wird nur auf Wassersäule über dem Fuß der Uferkontur.
        for oxbowIndex in terrain.meander.oxbows.indices {
            let oxbow = terrain.meander.oxbows[oxbowIndex]
            guard let nodeRange = oxbowNodeRange(count: oxbow.count) else { continue }
            let age = oxbowIndex < terrain.meander.oxbowAge.count
                ? terrain.meander.oxbowAge[oxbowIndex]
                : 0
            if clamp01(1 - age / WaterRender.oxbowVisibleYears) <= 0 { continue }
            for node in oxbow[nodeRange] {
                guard node.x.isFinite, node.z.isFinite,
                      abs(node.x) < 1e9, abs(node.z) < 1e9 else { continue }
                let centerX = Int(node.x.rounded()), centerY = Int(node.z.rounded())
                for (offsetX, offsetY) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let i = centerX + offsetX, j = centerY + offsetY
                    guard i >= 0, i < n, j >= 0, j < n else { continue }
                    let k = j * n + i
                    guard hf[k] > sea, h[k] > sea,
                          hf[k] - h[k] > WaterRender.pondContourLo else { continue }
                    sd[k] = max(sd[k], haloIntensity)
                    mstamp[k] = true
                }
            }
        }

        // KOHÄRENZ-FILTER über Fluss- UND See-Zellen gemeinsam (4er-Nachbarschaft): Die
        // Braid-Ebenen tragen tausende isolierte Wasser-Fetzen, die als blaue Punktfelder
        // erschienen. Unter `componentFadeLoCells` bleibt eine Komponente unsichtbar, bis
        // `componentFadeHiCells` steigt die Deckkraft linear, damit wachsende Seen nicht
        // aufploppen. Flüsse sind durch die Kette oben lange Komponenten, Zubringer hängen am
        // See. Der See-Kanal blendet weich ein, der Fluss-Kanal wird nur GEGATET (Herleitung
        // in `WaterRender`, Wächter: `WaterRenderTests`).
        refill(&rawWet, with: false, count: cnt)
        refill(&capped, with: false, count: cnt)
        // EIN Durchlauf für alles, was vor der Kohärenz-Maske stehen muss (eigene
        // Vollbild-Schleifen kosteten messbar Zeit): `rawWet` (die Schwelle ist zugleich die
        // Delta-FRONT der Bänder), der Korridor-Deckel und die Bank-Schranke.
        //
        // Der Deckel nimmt das D8-Raster unter einem Band auf den Saum zurück. Er gilt nur
        // für `mstamp`-Zellen: Ohne Band hieße er Saum ohne Wasser darin.
        //
        // Bank-Schranke (`WaterRender.rasterBarBandReachCells`): zuerst der Abfluss der
        // sichtbaren Bänder an ihren Zentrumslinien-Zellen.
        let barAge = terrain.barAge
        let barCheck = bandCoverage.count == cnt && barAge.count == cnt
            && cellArea > 0 && cellArea.isFinite
        if barCheck {
            refill(&waterBandQ, with: 0, count: cnt)
            for (chIndex, ch) in terrain.meander.channels.enumerated()
            where chIndex < bandChannelFlags.count && bandChannelFlags[chIndex] {
                for (i, node) in ch.nodes.enumerated() where i < ch.discharge.count {
                    guard node.x.isFinite, node.z.isFinite, ch.discharge[i].isFinite else { continue }
                    let k = nearestCell(node.x, node.z, n: n)
                    if bandCoverage[k] >= WaterRender.rasterBarBandCoverage {
                        waterBandQ[k] = max(waterBandQ[k], ch.discharge[i])
                    }
                }
            }
        }
        let reach = WaterRender.rasterBarBandReachCells
        let bandQ = waterBandQ   // lokal: die Suche liest es je Kandidat bis zu 33² Mal
        for k in 0..<cnt {
            // Raster-Fluss auf einer Bank neben einem Band mit mindestens so großem Fluss ist
            // die D8-Abkürzung über den Gleithang, dort nur Saum. Ein Abzweig kehrt nicht
            // zurück und zählt nicht dazu. Gesucht wird nur für die wenigen Bank-Zellen, ein
            // Vollbild-Maximumfilter kostete gemessen 2 ms je Aufruf.
            if barCheck && barAge[k] >= 0 && sd[k] > haloIntensity && waterDeparture[k] == 0 {
                let need = WaterRender.rasterBarBandDischargeRatio * area[k] / cellArea
                let i = k % n, j = k / n
                var found = false
                search: for jj in max(0, j - reach)...min(n - 1, j + reach) {
                    for ii in max(0, i - reach)...min(n - 1, i + reach) where bandQ[jj * n + ii] >= need
                        && bandQ[jj * n + ii] > 0 {
                        found = true; break search
                    }
                }
                if found { sd[k] = haloIntensity }
            }
            // Strandsee (Lagune): Boden unter dem Meer, Spiegel nur eine flache Schwelle
            // darüber. Im Bild ist sie Meerwasser (wie in `openWaterSurface`), als See stünde
            // sie dunkel im Türkis.
            let lagoon = h[k] <= sea && hf[k] - sea < WaterRender.lagoonMaxRise
            rawWet[k] = hf[k] > sea && hf[k] - h[k] > WaterRender.lakeRawWetDepth && !lagoon
            // Deckung des Bands an DIESER Zelle. Vor dem ersten Band-Bau gilt „voll".
            let cover = k < bandCoverage.count ? bandCoverage[k] : 1.0
            if mstamp[k] && sd[k] > haloIntensity {
                // ANTEILIG: nur so weit zurücknehmen, wie das Band hier wirklich deckt. Wo
                // seine Deckkraft ausläuft (Taper, Abfluss-Rampe, Kohärenz, Kaskaden), behält
                // das Raster sein Wasser, sonst risse der Lauf ab. Eine eigene
                // Kaskaden-Ausnahme über die Zell-Neigung ist verworfen: Sie sah auch das
                // Quergefälle an Talwänden und gab doppeltes Wasser
                // (`docs/river-belt-render-measurements.md` § C).
                sd[k] += (haloIntensity - sd[k]) * cover
                // Rest-Kandidat nur, wo das Band wirklich trägt: An einer Steilstufe läuft
                // seine Deckung gegen 0 aus, dort ist das Raster die Kaskade.
                if cover >= WaterRender.remnantMinBandCoverage { capped[k] = true }
            }
            // Was als Fluss gemalt WÜRDE, zählt für die Komponente.
            mask[k] = rawWet[k] || sd[k] >= WaterRender.riverMaskLo
        }
        refill(&componentFade, with: 0, count: cnt)
        refill(&seen, with: false, count: cnt)
        refill(&wetMeadow, with: false, count: cnt)
        let departureOpen = waterDepartureOpen
        for start in 0..<cnt where mask[start] && !seen[start] {
            floodFill(from: start, inside: mask, n: n, seen: &seen, stack: &waterStack, into: &waterComponent)
            // REST-FLECKEN am Band: Eine kleine Komponente NUR aus gedeckelten
            // Korridor-Zellen ist kein eigener Lauf, sondern der Raster-Rest unter einer
            // Bandkante; vom Gate sind Korridor-Zellen ausgenommen. Sie fällt auf den Saum
            // zurück. Stehendes Wasser gehört nie dazu, ein Mündungs-Korridor reicht in den
            // See.
            if waterComponent.count < WaterRender.wetMeadowMaxCells
                && waterComponent.allSatisfy({ capped[$0] && !rawWet[$0] }) {
                for k in waterComponent {
                    if sd[k] > haloIntensity { sd[k] = haloIntensity }
                    wetMeadow[k] = true
                }
                continue
            }
            // Ein Abzweig vom Band bis ins Meer ist kein Speckle, auch wenn er kurz ist: Das
            // Meer zählt nicht zur Komponente. Ein kurzer zwischen zwei Bändern bleibt unter
            // dem Gate.
            let fade = waterComponent.contains { departureOpen[$0] }
                ? 1 : WaterRender.componentFade(cells: waterComponent.count)
            if fade > 0 {
                for k in waterComponent { componentFade[k] = fade }
            }
        }
        // NASSE WIESE statt Tümpel-Teppich: stehendes Wasser als EIGENE Komponenten, ohne die
        // Zubringer. Kleine Tümpel ohne Band-/Altarm-Korridor malt der See-Kanal nicht, sie
        // gehen als `wetMeadow` an Material und Schutzmaske. Der Korridor liegt meist
        // außerhalb von `rawWet`, deshalb zählt auch der 4er-Nachbar.
        refill(&seen, with: false, count: cnt)
        for start in 0..<cnt where rawWet[start] && !seen[start] {
            floodFill(from: start, inside: rawWet, n: n, seen: &seen, stack: &waterStack, into: &waterComponent)
            let banded = waterComponent.contains { k in
                let i = k % n, j = k / n
                return mstamp[k] || (i > 0 && mstamp[k - 1]) || (i < n - 1 && mstamp[k + 1])
                    || (j > 0 && mstamp[k - n]) || (j < n - 1 && mstamp[k + n])
            }
            if WaterRender.isWetMeadow(pondCells: waterComponent.count, banded: banded) {
                for k in waterComponent { wetMeadow[k] = true }
            }
        }
        // BACH DURCH NASSE WIESE: Dort malt der See-Kanal nicht, die Kette oben endete aber
        // am Tümpel-Rand. Sie läuft deshalb nach denselben Regeln weiter, bis zum Meer oder
        // zu einem Tümpel, der Wasser BLEIBT. Es ist ein Faden von einer Zelle, der Tümpel
        // selbst bleibt Wiese.
        for entry in waterPondEntries where wetMeadow[entry.cell] {
            var val = entry.value
            var ri = entry.cell
            while sd[ri] < val {
                sd[ri] = val
                val = max(val - WaterRender.continuityDecayPerCell,
                          WaterRender.continuityFloor)
                let r = rec[ri]
                guard r >= 0 && r < cnt else { break }
                ri = Int(r)
                if h[ri] <= sea { break }
                if hf[ri] - h[ri] > WaterRender.lakeRawWetDepth && !wetMeadow[ri] { break }
            }
        }

        // Der G-Kanal ist ein See-GATE: Er sagt, WO ein See sichtbar ist. Uferlinie und Tiefe
        // kommen aus `waterLevel − h`; ein zell-binär geschwelltes Tiefenfeld gäbe nur
        // Treppen.
        refill(&lk, with: 0, count: cnt)
        sd.withUnsafeMutableBufferPointer { sdb in
        lk.withUnsafeMutableBufferPointer { lkb in
        mstamp.withUnsafeBufferPointer { msb in
        componentFade.withUnsafeBufferPointer { cfb in
        rawWet.withUnsafeBufferPointer { rwb in
        wetMeadow.withUnsafeBufferPointer { wmb in
            let pwm = wmb.baseAddress!
            let psd = sdb.baseAddress!, plk = lkb.baseAddress!
            let pms = msb.baseAddress!, pcf = cfb.baseAddress!
            let prw = rwb.baseAddress!
            parallelChunks(cnt) { lo, hi in
                for k in lo..<hi {
                    // Der Fluss-Kanal wird gegatet statt geblendet: Ein skalierter voller
                    // Lauf läge im Saum-Fenster und malte Saum ohne Wasser. Ausgenommen ist
                    // nur der Saum der Korridore; was ein Korridor darüber trägt, unterliegt
                    // dem Gate, sonst stünden Ein- bis Drei-Zell-Flecken neben den Bändern.
                    let gate = WaterRender.streamGate(componentFade: pcf[k])
                    if pms[k] {
                        if gate == 0 && psd[k] > haloIntensity { psd[k] = haloIntensity }
                    } else {
                        psd[k] *= gate
                    }
                    // Der See-Kanal blendet weich ein, auch im Korridor: Er darf keine
                    // Kleinst-Pfütze als See malen.
                    if prw[k] && !pwm[k] { plk[k] = pcf[k] }
                }
            }
        }}}}}}
        // RÄUMLICH glätten, sonst wirken die zell-binären Ränder als Pixel-Grieß. max(Kern,
        // Blur) statt reinem Blur: Die Kern-Intensität dünner Läufe bleibt voll.
        func blur3(_ src: [Double], into dst: inout [Double]) {
            // Schreibt nur dst[k] → zeilenparallel, bit-identisch.
            src.withUnsafeBufferPointer { sb in
            dst.withUnsafeMutableBufferPointer { db in
                let ps = sb.baseAddress!, pd = db.baseAddress!
                parallelChunks(n) { jLo, jHi in
                for j in jLo..<jHi {
                    for i in 0..<n {
                        let k = j * n + i
                        var s = 0.0, c = 0.0
                        for dj in max(0, j-1)...min(n-1, j+1) {
                            for di in max(0, i-1)...min(n-1, i+1) {
                                s += ps[dj * n + di]; c += 1
                            }
                        }
                        pd[k] = s / c
                    }
                }
                }
            }}
        }
        func blurMax(_ field: inout [Double], passes: Int) {
            for _ in 0..<passes {
                blur3(field, into: &blur)
                field.withUnsafeMutableBufferPointer { fb in
                blur.withUnsafeBufferPointer { bb in
                    let pf = fb.baseAddress!, pb = bb.baseAddress!
                    parallelChunks(cnt) { lo, hi in
                        for k in lo..<hi { pf[k] = max(pf[k], pb[k]) }
                    }
                }}
            }
        }
        if blurred {
            blurMax(&sd, passes: Self.streamBlurPasses)
            blurMax(&lk, passes: Self.lakeBlurPasses)
        }

        // Per-Zelle unabhängig → parallel, bit-identisch.
        out.withUnsafeMutableBufferPointer { ob in
        rec.withUnsafeBufferPointer { rcb in
        sd.withUnsafeBufferPointer { sdb in
        lk.withUnsafeBufferPointer { lkb in
        mstamp.withUnsafeBufferPointer { msb in
        mdx.withUnsafeBufferPointer { mdxb in
        mdz.withUnsafeBufferPointer { mdzb in
            let pout = ob.baseAddress!, prec = rcb.baseAddress!
            let psd = sdb.baseAddress!, plk = lkb.baseAddress!
            let pms = msb.baseAddress!, pmdx = mdxb.baseAddress!, pmdz = mdzb.baseAddress!
            parallelChunks(cnt) { lo, hi in
            for k in lo..<hi {
                // Richtung: gestempelte Mäander-Tangente, sonst rohe D8-Nachbardifferenz
                // (∈ {-1,0,1}, nicht normiert).
                var dx = 0.0, dz = 0.0
                if pms[k] {
                    dx = pmdx[k]; dz = pmdz[k]
                } else {
                    let r = prec[k]
                    if r >= 0 && r < cnt { dx = Double(Int(r) % n - k % n); dz = Double(Int(r) / n - k / n) }
                }
                let o = k * 4
                pout[o] = byte01(psd[k])
                pout[o + 1] = byte01(plk[k])
                pout[o + 2] = byte01(min(1, max(-1, dx)) * 0.5 + 0.5)
                pout[o + 3] = byte01(min(1, max(-1, dz)) * 0.5 + 0.5)
            }
            }
        }}}}}}}
        // `defer` tauscht den Byte-Puffer zurück; `[UInt8]` teilt ihn per CoW.
        return out
    }
}
