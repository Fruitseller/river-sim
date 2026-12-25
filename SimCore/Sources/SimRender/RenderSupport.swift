import Foundation
import SimCore

// Was mehrere Render-Module brauchen. Raster-Feld und Bänder müssen sich exakt einig sein:
// Sie teilen die Uferlinie (`openWaterSurface`), den Mündungs-Pfad (`mouthPath`) und die
// Band-Halbbreite. Die Kalibrierwerte dazu stehen in `SimCore.WaterRender`.

/// Datenparallel über disjunkte Index-Bereiche, nur für Pässe, deren Zellen allein ihren
/// eigenen Index schreiben: Das Ergebnis ist bit-identisch zur sequenziellen Schleife.
/// Gegenstück zu `Terrain.parallel`; die nicht-`@Sendable`-Signatur und `nonisolated(unsafe)`
/// sind dort begründet.
private let hostCoreCount = ProcessInfo.processInfo.activeProcessorCount
@inline(__always) func parallelChunks(_ count: Int, _ body: (Int, Int) -> Void) {
    let chunks = min(count, max(1, hostCoreCount * 4))
    if chunks <= 1 { body(0, count); return }
    nonisolated(unsafe) let unsafeBody = body
    DispatchQueue.concurrentPerform(iterations: chunks) { c in
        unsafeBody(count * c / chunks, count * (c + 1) / chunks)
    }
}

/// Klemme auf 0…1. Die KONSTANTE steht in beiden Klemmen zuerst: Swifts `min`/`max` geben bei
/// einem NaN-Operanden den ersten zurück, ein NaN in `value` wird so zu 0. Wer die Operanden
/// tauscht, reicht NaN durch.
@inline(__always)
func clamp01(_ value: Double) -> Double {
    min(1, max(0, value))
}

/// Weiche Stufe zwischen `edge0` und `edge1`, NaN in `x` wird zu 0 (`clamp01`).
///
/// Vorbedingung wie bei GLSL, nicht erzwungen: `edge0 < edge1`. Bei gleichen Kanten teilt die
/// Rampe durch 0, umgekehrt läuft sie rückwärts.
@inline(__always)
func smoothstep(_ edge0: Double, _ edge1: Double, _ x: Double) -> Double {
    let t = clamp01((x - edge0) / (edge1 - edge0))
    return t * t * (3 - 2 * t)
}

/// Ein 0…1-Wert als Byte, für alle RGBA8-Puffer dieses Moduls. Total, weil `UInt8(Double)`
/// bei NaN und ±∞ abbricht: NaN wird 0, ±∞ wird 0 bzw. 255, ein falsches Pixel ist besser als
/// ein Absturz. Jedes Byte belegt `[b/255, (b+1)/255)` (Wächter: `RenderByteTests`).
@inline(__always)
func byte01(_ value: Double) -> UInt8 {
    guard value > 0 else { return 0 }   // NaN fällt hier heraus
    guard value < 1 else { return 255 }
    return UInt8(value * 255)
}

/// Index der Zelle, deren Mitte dem Punkt am nächsten liegt (randgeklemmt).
@inline(__always)
func nearestCell(_ x: Double, _ z: Double, n: Int) -> Int {
    min(max(Int(z.rounded()), 0), n - 1) * n + min(max(Int(x.rounded()), 0), n - 1)
}

/// Setzt einen Arbeitspuffer auf `count` gleiche Werte; neu angelegt wird er
/// nur, wenn die Länge nicht stimmt oder ihn noch jemand hält.
func refill<T>(_ buffer: inout [T], with value: T, count: Int) {
    if buffer.count == count {
        buffer.withUnsafeMutableBufferPointer { $0.update(repeating: value) }
    } else {
        buffer = [T](repeating: value, count: count)
    }
}

/// Größter Wert im Quadrat ±`radius` um jede Zelle (≥ 0), separabel: Zeilen
/// nach `rows`, dann Spalten nach `out`. Jede Zelle schreibt nur sich selbst,
/// parallel also bit-identisch zur sequenziellen Schleife.
func maxFilter<T: BinaryFloatingPoint>(_ source: [T], radius: Int, n: Int, rows: inout [T], into out: inout [T]) {
    source.withUnsafeBufferPointer { sb in
    rows.withUnsafeMutableBufferPointer { rb in
    out.withUnsafeMutableBufferPointer { ob in
        let ps = sb.baseAddress!, pr = rb.baseAddress!, po = ob.baseAddress!
        parallelChunks(n) { jLo, jHi in
            for j in jLo..<jHi {
                for i in 0..<n {
                    var m: T = 0
                    for d in max(0, i - radius)...min(n - 1, i + radius) { m = max(m, ps[j * n + d]) }
                    pr[j * n + i] = m
                }
            }
        }
        parallelChunks(n) { jLo, jHi in
            for j in jLo..<jHi {
                for i in 0..<n {
                    var m: T = 0
                    for d in max(0, j - radius)...min(n - 1, j + radius) { m = max(m, pr[d * n + i]) }
                    po[j * n + i] = m
                }
            }
        }
    }}}
}

/// Zellen der Komponente um `start` (4er-Nachbarschaft über `inside`), nach
/// `component`; `seen` merkt sich die besuchten, `stack` ist Arbeitsspeicher.
func floodFill(from start: Int, inside: [Bool], n: Int, seen: inout [Bool],
               stack: inout [Int], into component: inout [Int]) {
    component.removeAll(keepingCapacity: true)
    stack.removeAll(keepingCapacity: true)
    stack.append(start); seen[start] = true
    while let k = stack.popLast() {
        component.append(k)
        let i = k % n, j = k / n
        if i > 0 && inside[k - 1] && !seen[k - 1] { seen[k - 1] = true; stack.append(k - 1) }
        if i < n - 1 && inside[k + 1] && !seen[k + 1] { seen[k + 1] = true; stack.append(k + 1) }
        if j > 0 && inside[k - n] && !seen[k - n] { seen[k - n] = true; stack.append(k - n) }
        if j < n - 1 && inside[k + n] && !seen[k + n] { seen[k + n] = true; stack.append(k + n) }
    }
}

/// Glättet eine D8-Kette, die in 45°-Schritten zickzackt: Am Knick verengte
/// der Krümmungs-Deckel (`WaterRender.ribbonCurvatureWidthFactor`) das Band
/// zur Spitze. Drei Durchgänge 1/4–1/2–1/4 mit dem Laufende (`fromX`/`fromZ`)
/// als festem Anker; das letzte Kettenglied bleibt ebenfalls fest.
func smoothedChain(_ path: [(x: Double, z: Double)], fromX: Double, fromZ: Double) -> [(x: Double, z: Double)] {
    guard path.count >= 2 else { return path }
    var smooth = [(x: fromX, z: fromZ)] + path
    for _ in 0..<3 {
        let raw = smooth
        for a in 1..<(raw.count - 1) {
            smooth[a].x = 0.5 * raw[a].x + 0.25 * (raw[a - 1].x + raw[a + 1].x)
            smooth[a].z = 0.5 * raw[a].z + 0.25 * (raw[a - 1].z + raw[a + 1].z)
        }
    }
    return Array(smooth.dropFirst())
}

/// Feldwert an kontinuierlicher Grid-Position (bilinear, randgeklemmt).
@inline(__always)
func bilinearGrid(_ field: [Double], _ gx: Double, _ gz: Double, n: Int) -> Double {
    // Bei unzureichender Gittergröße oder nicht-endlichen/übermäßigen Koordinaten
    // defensiv abbrechen statt beim Index-Cast oder Pufferzugriff zu trappen.
    guard n >= 2, field.count >= n * n,
          gx.isFinite, gz.isFinite,
          abs(gx) < 1e9, abs(gz) < 1e9 else {
        if n == 1 && field.count >= 1 { return field[0] }
        return 0
    }
    // Ganzzahl-Klemme auf 0…n−2, nur die Gewichte laufen über `clamp01`.
    let xi = min(max(Int(gx), 0), n - 2), yi = min(max(Int(gz), 0), n - 2)
    let fx = clamp01(gx - Double(xi)), fy = clamp01(gz - Double(yi))
    let k = yi * n + xi
    return field[k] * (1 - fx) * (1 - fy) + field[k + 1] * fx * (1 - fy)
         + field[k + n] * (1 - fx) * fy + field[k + n + 1] * fx * fy
}

/// Wasseroberfläche über einer Zelle, falls sie unter offenem Wasser liegt —
/// `nil` = trocken. Meer und See sind zwei verschiedene Flächen: das Meer
/// liegt als eigene Ebene auf `cfg.sea` (Priority-Flood füllt es NICHT auf,
/// `hf == h` unter Meereshöhe), Seen tragen ihren ratenbegrenzten
/// Darstellungs-Spiegel `waterLevel`. Die Präsenz-Schwelle ist der Fuß der
/// Uferkontur (`WaterRender.pondContourLo`).
@inline(__always)
func openWaterSurface(_ k: Int, h: [Double], wl: [Double], sea: Double) -> Double? {
    guard k >= 0, k < h.count, k < wl.count else { return nil }
    if h[k] <= sea { return sea }
    let pond = wl[k] - h[k]
    if wl[k] > sea && pond > WaterRender.pondContourLo { return wl[k] }
    return nil
}

/// Knoten-Indizes eines Altarms mit `count` Knoten, die gemalt bzw. gestempelt werden, `nil`
/// = der Altarm zählt nicht. EINE Auswahl für Wasserfeld, Altarm-Bänder und Gürtel-Material:
/// Sie müssen dieselben Schleifen meinen, sonst steht Wasser ohne Ried oder Ried ohne Wasser.
///
/// Die Hals-Enden werden getrimmt: Sie liegen eng beieinander, breit gestempelt schlösse sich
/// der Altarm zum Wasserring. Der Alters-Fade gehört nicht hierher, er gilt nur für das
/// Wasser. Wächter: `OxbowNodeRangeTests`.
func oxbowNodeRange(count: Int) -> ClosedRange<Int>? {
    guard count >= WaterRender.oxbowMinimumNodes else { return nil }
    let trim = min(WaterRender.oxbowMaximumTrimmedNodes, max(1, count / 8))
    let first = trim, last = count - trim - 1
    guard last - first >= 2 else { return nil }
    return first...last
}

/// Knotenzahl eines Mäanderlaufs, die der Render zeichnet. Der letzte Knoten eines Zubringers
/// ist sein Anschluss im Hauptlauf. Wandert der Zubringer, bleibt der Anschluss stehen, das
/// letzte Segment wird lang und läuft schräg oder zurück über den eigenen Lauf. Gezeichnet
/// wird deshalb nur bis vor das erste Endsegment über `WaterRender.ribbonJunctionJumpCells`;
/// den Rest übernimmt die Mündung (`mouthPath`) bzw. der Anschluss ans Band des Hauptlaufs
/// (`RiverRibbonRenderer.joinPath`).
func renderNodeCount(_ nodes: [MeanderNode]) -> Int {
    var m = nodes.count
    let limit = WaterRender.ribbonJunctionJumpCells * WaterRender.ribbonJunctionJumpCells
    while m > 2 {
        let dx = nodes[m - 1].x - nodes[m - 2].x, dz = nodes[m - 1].z - nodes[m - 2].z
        guard dx * dx + dz * dz > limit else { break }
        m -= 1
    }
    return m
}

/// Knoten-Indizes `0..<count` ohne Haarnadeln: Ein innerer Knoten, an dem die Linie um mehr
/// als `WaterRender.ribbonHairpinCos` wendet, fällt weg, bis keiner mehr wendet. Aus einem Z
/// wird so ein Lauf; Anfang und Ende bleiben.
func hairpinFreeIndices(_ nodes: [MeanderNode], count: Int) -> [Int] {
    var keep = Array(0..<min(count, nodes.count))
    var changed = true
    while changed && keep.count > 2 {
        changed = false
        var a = 1
        while a < keep.count - 1 && keep.count > 2 {
            let p0 = nodes[keep[a - 1]], p1 = nodes[keep[a]], p2 = nodes[keep[a + 1]]
            let ux = p1.x - p0.x, uz = p1.z - p0.z, vx = p2.x - p1.x, vz = p2.z - p1.z
            let lu = (ux * ux + uz * uz).squareRoot(), lv = (vx * vx + vz * vz).squareRoot()
            if lu < 1e-9 || lv < 1e-9 || (ux * vx + uz * vz) / (lu * lv) < WaterRender.ribbonHairpinCos {
                keep.remove(at: a)
                changed = true
            } else {
                a += 1
            }
        }
    }
    return keep
}

/// Halbbreite (Zellen) aus dem Abfluss `q` (Zellen Einzugsgebiet), bezogen
/// auf die Render-Schwelle der Config. Kurve und Grenzen:
/// `WaterRender.ribbonHalfWidthCells`.
@inline(__always)
func ribbonHalfWidthCells(_ q: Double, cfg: SimConfig) -> Double {
    WaterRender.ribbonHalfWidthCells(dischargeCells: q,
                                     referenceCells: cfg.renderMinCells)
}

/// Mündungs-Pfad: Zellzentren vom letzten Zentrumslinien-Knoten dem
/// D8-Empfänger folgend, bis das Band tief genug in der Wasserfläche liegt: im
/// See `WaterRender.mouthOverlapCells`, im Meer `WaterRender.mouthSeaCells`.
/// Leer = binnen `WaterRender.mouthSearchCells` kein Wasser.
///
/// Beide Pfade brauchen ihn: Das Band baut daraus seine Mündung, das Wasserfeld stempelt
/// denselben Korridor als Saum, sonst malte das D8-Raster darunter einen zweiten Fluss.
///
/// Meer: Erreicht der Strahl in Laufrichtung (`dirX`/`dirZ`) binnen
/// `WaterRender.mouthRayLandCells` Zellen das Meer, läuft die Mündung auf ihm (`mouthRay`).
/// Die D8-Kette setzt am Laufende schräg an, und am Knick verengt der Krümmungs-Deckel das
/// Band zur Spitze (`docs/zielbild-measurements.md` § Delta, Mündung).
func mouthPath(_ terrain: Terrain, fromX: Double, fromZ: Double,
               dirX: Double = 0, dirZ: Double = 0) -> [(x: Double, z: Double, surface: Double?)] {
    let n = terrain.cfg.n
    // Bei leerem Terrain oder ungültigen Eingaben defensiv abbrechen statt OOB
    // im Empfängernetz oder beim Double-zu-Int-Cast zu trappen.
    guard n > 0, terrain.h.count >= n * n,
          terrain.receiver.count >= n * n, terrain.waterLevel.count >= n * n,
          fromX.isFinite, fromZ.isFinite,
          abs(fromX) < 1e9, abs(fromZ) < 1e9 else { return [] }
    let h = terrain.h, wl = terrain.waterLevel, rec = terrain.receiver
    let sea = terrain.cfg.sea
    if dirX.isFinite, dirZ.isFinite,
       let ray = mouthRay(n: n, h: h, wl: wl, sea: sea, fromX: fromX, fromZ: fromZ, dirX: dirX, dirZ: dirZ) {
        return ray
    }
    var k = nearestCell(fromX, fromZ, n: n)
    var path: [(x: Double, z: Double, surface: Double?)] = []
    var wetCells = 0.0
    for _ in 0..<WaterRender.mouthSearchCells {
        let r = rec[k]
        if r < 0 || r >= n * n { break }
        k = Int(r)
        let surface = openWaterSurface(k, h: h, wl: wl, sea: sea)
        path.append((Double(k % n), Double(k / n), surface))
        if surface != nil {
            wetCells += 1
            if wetCells >= WaterRender.mouthOverlapCells + 1 { break }
        }
    }
    guard path.contains(where: { $0.surface != nil }) else { return [] }
    // Trockene Nachzügler abschneiden (die Kette kann hinter dem Wasser über eine Nehrung
    // laufen): Das Band muss IN der Wasserfläche enden.
    while let last = path.last, last.surface == nil { path.removeLast() }
    // Meereszellen haben keinen D8-Empfänger, die Kette endet an der ersten. Das Band liefe
    // damit schon auf dem Strand aus. Es läuft deshalb geradeaus weiter, bis es
    // `mouthSeaCells` Zellen im Meer liegt. Ausgeblendet wird ab der Wasserlinie über
    // `mouthOverlapCells` (`RiverRibbonRenderer`).
    if let last = path.last, let surface = last.surface, surface <= sea {
        var dx = last.x - fromX, dz = last.z - fromZ
        let dl = (dx * dx + dz * dz).squareRoot()
        if dl > 1e-9 {
            dx /= dl; dz /= dl
            var x = last.x, z = last.z
            while wetCells < WaterRender.mouthSeaCells {
                x += dx; z += dz
                let ci = Int(x.rounded()), cj = Int(z.rounded())
                guard ci >= 0, ci < n, cj >= 0, cj < n,
                      let s = openWaterSurface(cj * n + ci, h: h, wl: wl, sea: sea), s <= sea
                else { break }
                path.append((x, z, s))
                wetCells += 1
            }
        }
    }
    let smooth = smoothedChain(path.map { ($0.x, $0.z) }, fromX: fromX, fromZ: fromZ)
    return zip(smooth, path).map { ($0.x, $0.z, $1.surface) }
}

/// Geradeaus-Mündung ins Meer (s. `mouthPath`): Schritte von einer Zelle
/// entlang der Laufrichtung, höchstens `mouthRayLandCells` über Land, dann
/// bis `mouthSeaCells` Zellen im Meer. `nil`, wenn der Strahl das Meer nicht
/// erreicht oder vorher in einen See läuft — dann gilt die D8-Kette.
private func mouthRay(n: Int, h: [Double], wl: [Double], sea: Double, fromX: Double, fromZ: Double,
                      dirX: Double, dirZ: Double) -> [(x: Double, z: Double, surface: Double?)]? {
    let dl = (dirX * dirX + dirZ * dirZ).squareRoot()
    guard dl > 1e-9 else { return nil }
    let ux = dirX / dl, uz = dirZ / dl
    var path: [(x: Double, z: Double, surface: Double?)] = []
    var x = fromX, z = fromZ, land = 0, wet = 0.0
    while wet < WaterRender.mouthSeaCells {
        x += ux; z += uz
        let ci = Int(x.rounded()), cj = Int(z.rounded())
        guard ci >= 0, ci < n, cj >= 0, cj < n else { break }
        let surface = openWaterSurface(cj * n + ci, h: h, wl: wl, sea: sea)
        if let s = surface {
            if s > sea { return wet > 0 ? path : nil }   // See: D8-Kette
            wet += 1
        } else {
            if wet > 0 { break }                          // Bank im Meer: Ende
            land += 1
            if land > WaterRender.mouthRayLandCells { return nil }
        }
        path.append((x, z, surface))
    }
    return wet > 0 ? path : nil
}
