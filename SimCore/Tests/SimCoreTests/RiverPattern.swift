import XCTest
@testable import SimCore

// Flussmuster je Abschnitt (Issue #289): spezifische Strömungsleistung ω,
// Breite/Tiefe, Uferbewuchs, beobachtetes Muster und die Vorhersage aus der
// Literatur (Recherche `docs/research-river-geomorphology-simulation.md` § 1).
// Reine Messung, ändert keinen Sim-Zustand. Messreihe und Befunde:
// `docs/river-pattern-measurements.md`.
//
// MASSSTAB. ω und die Leopold-Wolman-Linie brauchen physikalische Einheiten;
// die Messung nimmt den Physik-Maßstab aus dem Kopf von `SimConfig`
// (s. `metersPerWorldUnit` ff.).
// Die Trennschärfe (AUC) ist davon unabhängig: ω_v und S·Q^0,44 skalieren mit
// jedem Maßstab nur um einen konstanten Faktor, die Rangfolge der Abschnitte
// bleibt gleich. Vom Maßstab hängen nur die Schwellen der Vorhersage ab.
enum RiverPattern {

    // MARK: - Maßstab und Literaturwerte

    /// 1 Welteinheit = 1 km, also `cellSize` ≈ 156 m (Physik-Maßstab, Kopf von
    /// `SimConfig`). Mit dem früher an `meanderBeltDepthPerWidth` angenommenen
    /// 1 Welteinheit ≈ 100 m wäre ein Einzugsgebiet von 2000 Zellen 0,5 km²
    /// groß, aber 60 m breit gemalt; das passt zu keiner hydraulischen Geometrie.
    static let metersPerWorldUnit = 1000.0
    /// 1 Sim-Höhe = 4000 m, der Bezug des Klima-Gradienten (`climateLapseRate`,
    /// Gipfel der frischen Insel ≈ 2400 m).
    static let metersPerHeightUnit = 4000.0
    /// Bankvoll-Abflussspende: 1 m³/s je km² Einzugsgebiet. Die Sim kennt keinen
    /// Abfluss in m³/s, nur das regengewichtete Einzugsgebiet (`area` aus
    /// `flowWeight`, Σ Gewicht über Land = Zahl der Landzellen). Für kleine bis
    /// mittlere humide Einzugsgebiete liegt die Hochwasserspende bei
    /// 0,1–2 m³/s/km²; ω_v wächst mit der Wurzel der Spende, der
    /// Leopold-Wolman-Index mit Spende^0,44, ω_sim (feste gemalte Breite)
    /// linear.
    static let bankfullYield = 1.0e-6     // m³/s je m²
    /// Mittlere Korngröße für die van-den-Berg-Linie: Kies, 20 mm. Die Sim führt
    /// keine Korngröße.
    static let d50 = 0.02
    /// Übergang mäandrierend → verzweigt nach van den Berg (1995):
    /// ω_v = 900 · D50^0,42 (W/m², D50 in m), bei 20 mm ≈ 174 W/m². Die
    /// Schwelle gilt für die POTENZIELLE spezifische Strömungsleistung mit
    /// Regime-Breite `vdbWidthCoefficient`·√Q statt der beobachteten Breite:
    /// die Breite hängt selbst vom Muster ab, und die Sim malt sie aus `area`
    /// (~1 km bei 150 m³/s, das 27-Fache der Regime-Breite).
    static var omegaBraidThreshold: Double { 900 * pow(d50, 0.42) }
    /// Regime-Breite W = α · √Q (m, Q in m³/s) nach van den Berg (1995);
    /// Kleinhans & van den Berg (2011) geben α = 4,7 für Sand- und 3,0 für
    /// Kiesbett-Flüsse. Zu `d50` = 20 mm (Kies) gehört 3,0.
    static let vdbWidthCoefficient = 3.0
    /// Leopold & Wolman (1957): verzweigt oberhalb S = 0,012 · Q^−0,44 (Q in m³/s).
    static let lwCoefficient = 0.012
    static let lwExponent = -0.44

    // MARK: - Abschnitte und Muster

    /// Netz = Strahler-Ordnung ab 3 auf dem D8-Netz, dieselbe Schwelle wie der
    /// Band-Render (`strahlerOrders(minCells: meanderMinCells)`).
    static let minOrder: Int32 = 3
    /// Abschnittslänge in Zellen (~9 km). Kürzer als eine Mäanderwellenlänge
    /// (60–80 Zellen) misst die Sinuosität nur einen Bogen; länger mischt
    /// Gefälle über Stufen hinweg.
    static let reachCells = 60
    /// Reste darunter hängen am vorigen Stück; ganze Strecken darunter fallen weg.
    static let minReachCells = 30
    /// Ein Faden trägt mindestens diesen Anteil des D8-Abflusses (`areaMFD`
    /// gegen `area` der Abschnittszelle).
    static let threadFraction = 0.15
    /// Verzweigt ab einem mittleren Fadenzahl-Index (braiding index) von 1,5.
    static let braidIndexMin = 1.5
    /// Zwei Fäden zählen nur getrennt, wenn zwischen ihnen eine Bank steht: die
    /// höchste Sohle in der Lücke liegt mindestens so viele Bankvoll-Tiefen
    /// über der höheren der beiden Fadensohlen. Bankvoll-Tiefe nach dem eigenen
    /// Gesetz der Sim (`meanderBeltDepthPerWidth` × Breite); eine Bank wächst
    /// real bis etwa auf Bankvoll-Höhe, die Hälfte lässt Spielraum für junge
    /// Bänke. Ohne das Kriterium zählte jede Rinne, in die `areaMFD` auf
    /// flachem Boden Abfluss verteilt, als eigener Faden (Messreihe, erste
    /// Fassung, `docs/river-pattern-measurements.md`).
    /// `RS_BAR_DEPTHS` überschreibt den Wert für die Empfindlichkeits-Probe.
    static let barMinDepths = ProcessInfo.processInfo.environment["RS_BAR_DEPTHS"]
        .flatMap { Double($0) } ?? 0.5
    /// Mäandrierend ab Sinuosität 1,3 (Issue #289).
    static let sinuosityMin = 1.3
    /// Wassersäule `hf − h`, ab der eine Zelle Becken ist (wie im `braidPass`).
    static let pondDepth = 0.015

    enum Pattern: Int, CaseIterable {
        /// Fadenzahl-Index mit Bank-Kriterium ≥ `braidIndexMin`.
        case braided
        /// Auf einem wandernden Gürtel-Lauf mit Sinuosität > `sinuosityMin`.
        case meandering
        /// Sinuosität > `sinuosityMin`, aber der Lauf ist nicht mobil (Kerbtal,
        /// D8-Linie): gewunden, kein Mäander im Sinn der Bankdynamik.
        case sinuousFixed
        case straight

        var label: String {
            switch self {
            case .braided: "verzweigt"
            case .meandering: "mäandrierend"
            case .sinuousFixed: "gewunden, fest"
            case .straight: "gerade"
            }
        }
    }

    struct Reach {
        var cells: [Int] = []
        /// Einzugsgebiet (Zellen, regengewichtet), Mittel über den Abschnitt.
        var qCells = 0.0
        /// Bankvoll-Abfluss (m³/s) aus `qCells` und `bankfullYield`.
        var discharge = 0.0
        /// Sohlgefälle entlang des Laufs (m/m).
        var slope = 0.0
        /// Kanalbreite (m) wie der Render sie malt.
        var width = 0.0
        /// Bankvoll-Tiefe (m) aus dem Querprofil: niedrigere Uferkante − Sohle.
        var depth = 0.0
        var widthDepth: Double { depth > 0 ? width / depth : .infinity }
        /// Mittlerer Bewuchs (`veg`) an beiden Ufern.
        var bankVeg = 0.0
        /// Mittlere Fadenzahl je Querschnitt, Fäden durch Bänke getrennt
        /// (`barMinDepths`).
        var braidIndex = 0.0
        /// Dasselbe ohne Bank-Kriterium: jede Lücke trennt (erste Fassung).
        var mfdThreadIndex = 0.0
        /// Nur Laufkriterium, ohne Bank: jede Lücke trennt, Fäden neben dem
        /// Kanal brauchen ein eigenes D8-Einzugsgebiet unter der Schwelle.
        var courseThreadIndex = 0.0
        /// Gürtel-Knoten des zugeordneten Laufs, die nicht in der längsten
        /// steigenden Folge liegen (Ausflüge zu einem anderen Bogen), und ob
        /// die Folge dadurch einen anderen Knotenbereich als min…max misst.
        var droppedHits = 0
        var rangeTrimmed = false
        /// Sinuosität: des zugeordneten Gürtel-Laufs, sonst der geglätteten D8-Linie.
        var sinuosity = 0.0
        /// Ein Gürtel-Lauf deckt den Abschnitt, und er ist dort überwiegend mobil.
        var beltMatched = false
        var beltMobile = false
        /// Anteil der Abschnittszellen, die ein Lauf-Knoten (innerhalb der halben Kanalbreite plus eine Zelle) deckt.
        var beltCover = 0.0
        /// Potenzielle spezifische Strömungsleistung ω_v = ρgQS / (α·√Q),
        /// der Prädiktor nach van den Berg.
        var omega = 0.0
        /// ω mit der gemalten Sim-Breite statt der Regime-Breite (nur Ausgabe).
        var omegaSim = 0.0
        /// S / S_LW; über 1 sagt Leopold-Wolman „verzweigt".
        var lwIndex = 0.0
        var observed = Pattern.straight
        /// Halbe gemalte Kanalbreite in Zellen (`ribbonHalfWidthCells`).
        var halfWidthCells = 0.0
        /// Abgetastete Querschnitte (je zweite Abschnittszelle): Gitterzellen
        /// von −`sectionReach` bis +`sectionReach` in halben Zellen um die
        /// D8-Zelle, dieselben Punkte, die das Faden-Kriterium liest. Für den
        /// Braid-Messlauf (Issue #304, `BraidReach.swift`).
        var sections: [[Int]] = []
        /// Die D8-Abschnittszelle je Querschnitt (`path[i]`), aus deren
        /// Abfluss das Faden-Kriterium `qRef` liest; parallel zu `sections`.
        var sectionCenters: [Int] = []
        /// Halbe Querschnittslänge in Zellen (±4 Halbbreiten, mindestens 4).
        var sectionReach = 0.0
        var predictedBraidedOmega: Bool { omega > RiverPattern.omegaBraidThreshold }
        var predictedBraidedLW: Bool { lwIndex > 1 }
    }

    struct Survey {
        var reaches: [Reach] = []
        /// Abschnitte, die überwiegend in Becken liegen (ausgelassen).
        var lakeReaches = 0
        /// Abschnitte mit Sohlgefälle ≤ 0 (über Stufen/Senken; ausgelassen).
        var flatReaches = 0
    }

    /// D8-Segmente zwischen Zusammenflüssen im Netz ab `minOrder`, in Stücke
    /// von `reachCells` geschnitten. Deterministisch (Kopfzellen in Indexfolge).
    static func segments(_ t: Terrain) -> [[Int]] {
        let cnt = t.cfg.count
        let orders = t.strahlerOrders(minCells: t.cfg.meanderMinCells)
        guard orders.count == cnt else { return [] }
        var inNet = [Bool](repeating: false, count: cnt)
        for k in 0..<cnt where orders[k] >= minOrder && !(t.underIce.isEmpty ? false : t.underIce[k]) {
            inNet[k] = true
        }
        var donors = [Int32](repeating: 0, count: cnt)
        for k in 0..<cnt where inNet[k] {
            let r = Int(t.receiver[k])
            if r >= 0, inNet[r] { donors[r] += 1 }
        }
        var out: [[Int]] = []
        for head in 0..<cnt where inNet[head] && donors[head] != 1 {
            var path = [head], k = head
            while true {
                let r = Int(t.receiver[k])
                guard r >= 0, inNet[r], donors[r] == 1 else { break }
                path.append(r); k = r
            }
            guard path.count >= minReachCells else { continue }
            var start = 0
            while start < path.count {
                var end = min(path.count, start + reachCells)
                if path.count - end < minReachCells { end = path.count }
                out.append(Array(path[start..<end]))
                start = end
            }
        }
        return out
    }

    static func survey(_ t: Terrain) -> Survey {
        let n = t.cfg.n, cs = t.cfg.cellSize, cellArea = cs * cs
        let channels = t.meander.channels
        // Gürtel-Stempel: je Zelle ein Lauf-Knoten, dessen Kanal sie deckt
        // (halbe Kanalbreite plus eine Zelle, mindestens 1,5 Zellen), bei
        // Überlappung der abflussstärkere Lauf. Die D8-Rinne liegt irgendwo im
        // Kanal: mit festen 1,5 Zellen deckte der Stempel an den breiten
        // Läufen (6,4 Zellen) nur ein Drittel der Abschnittszellen.
        var stampCh = [Int32](repeating: -1, count: n * n)
        var stampNode = [Int32](repeating: -1, count: n * n)
        var stampQ = [Double](repeating: -1, count: n * n)
        var mobile: [[Bool]] = []
        func hAt(_ p: MeanderNode) -> Double {
            t.h.withUnsafeBufferPointer { Terrain.bilinear($0.baseAddress!, n, p.x, p.z) }
        }
        for (ci, ch) in channels.enumerated() {
            let g = MeanderState.beltGeometry(ch, config: t.cfg, heightAt: hAt)
            mobile.append(ch.nodes.indices.map {
                g.mob[$0] > 0 && ch.discharge[$0] >= t.cfg.meanderBeltMinCells
            })
            for (ni, p) in ch.nodes.enumerated() {
                let q = ch.discharge[ni]
                let rad = max(1.5, 0.5 * MeanderState.beltWidthCells(discharge: q, config: t.cfg) + 1)
                let ri = Int(rad.rounded(.up))
                for dz in -ri...ri {
                    for dx in -ri...ri {
                        let x = Int(p.x.rounded()) + dx, z = Int(p.z.rounded()) + dz
                        guard x >= 0, z >= 0, x < n, z < n else { continue }
                        let ddx = Double(x) - p.x, ddz = Double(z) - p.z
                        guard ddx * ddx + ddz * ddz <= rad * rad else { continue }
                        let k = z * n + x
                        if q > stampQ[k] { stampQ[k] = q; stampCh[k] = Int32(ci); stampNode[k] = Int32(ni) }
                    }
                }
            }
        }

        var s = Survey()
        let hUnit = metersPerHeightUnit, xUnit = metersPerWorldUnit
        t.h.withUnsafeBufferPointer { hb in
            let ph = hb.baseAddress!
            for path in segments(t) {
                let c = path.count
                var pond = 0
                for k in path where t.hf[k] - t.h[k] > pondDepth { pond += 1 }
                if 2 * pond >= c { s.lakeReaches += 1; continue }
                var len = 0.0
                for i in 1..<c {
                    let a = path[i - 1], b = path[i]
                    len += (a % n != b % n && a / n != b / n) ? 2.0.squareRoot() : 1
                }
                let drop = t.h[path[0]] - t.h[path[c - 1]]
                if drop <= 0 { s.flatReaches += 1; continue }
                var r = Reach(cells: path)
                r.qCells = path.reduce(0) { $0 + t.area[$1] } / (Double(c) * cellArea)
                r.discharge = bankfullYield * r.qCells * cellArea * xUnit * xUnit
                r.slope = drop * hUnit / (len * cs * xUnit)
                let halfW = WaterRender.ribbonHalfWidthCells(dischargeCells: r.qCells,
                                                             referenceCells: t.cfg.renderMinCells)
                r.width = 2 * halfW * cs * xUnit

                // Querschnitte je zweite Zelle: Tiefe, Ufer-Bewuchs, Fäden.
                let bank = max(1.5, halfW + 1)
                let reachR = max(4.0, 4 * halfW)
                let barHeight = barMinDepths * t.cfg.meanderBeltDepthPerWidth * 2 * halfW * cs
                r.halfWidthCells = halfW
                r.sectionReach = reachR
                var depths: [Double] = [], veg = 0.0, vegN = 0, threads = 0, rawThreads = 0, courseThreads = 0, sections = 0
                for i in stride(from: 0, to: c, by: 2) {
                    let a = path[max(0, i - 3)], b = path[min(c - 1, i + 3)]
                    let tx = Double(b % n - a % n), tz = Double(b / n - a / n)
                    let tl = (tx * tx + tz * tz).squareRoot()
                    guard tl > 1e-9 else { continue }
                    let px = -tz / tl, pz = tx / tl
                    let ox = Double(path[i] % n), oz = Double(path[i] / n)
                    let reach = reachR + 1
                    guard ox - reach >= 1, oz - reach >= 1,
                          ox + reach <= Double(n - 2), oz + reach <= Double(n - 2) else { continue }
                    func hAtD(_ d: Double) -> Double { Terrain.bilinear(ph, n, ox + px * d, oz + pz * d) }
                    func cellAt(_ d: Double) -> Int {
                        Int((oz + pz * d).rounded()) * n + Int((ox + px * d).rounded())
                    }
                    // Die D8-Rinne liegt irgendwo im Kanal, nicht in seiner
                    // Mitte: das Profil zentriert auf die tiefste Sohle im
                    // Fenster ±halfW, sonst fiele ein Uferpunkt in den Kanal
                    // und die Tiefe käme zu klein heraus.
                    var bed = Double.infinity, mid = 0.0, d = -halfW
                    while d <= halfW + 1e-9 { let hd = hAtD(d); if hd < bed { bed = hd; mid = d }; d += 0.5 }
                    var topL = -Double.infinity, topR = -Double.infinity
                    d = bank
                    while d <= bank + 1 + 1e-9 {
                        topL = max(topL, hAtD(mid - d)); topR = max(topR, hAtD(mid + d)); d += 0.5
                    }
                    depths.append(max(0, min(topL, topR) - bed) * hUnit)
                    veg += t.veg[cellAt(mid - bank)] + t.veg[cellAt(mid + bank)]; vegN += 2
                    // Fäden: zusammenhängende Läufe von Zellen, die mindestens
                    // `threadFraction` des Abflusses führen; Lücke ab einer Zelle.
                    // Je Lauf die tiefste Sohle, je Lücke die höchste.
                    let qRef = max(threadFraction * t.area[path[i]], t.cfg.braidMinCells * cellArea)
                    func scan(_ isThread: (Int, Double) -> Bool) -> (bed: [Double], gapTop: [Double]) {
                        var runBed: [Double] = [], gapTop: [Double] = []
                        var inRun = false, gap = 0, top = -Double.infinity
                        var d = -reachR
                        while d <= reachR + 1e-9 {
                            let k = cellAt(d)
                            if t.hf[k] > t.cfg.sea && t.areaMFD[k] >= qRef && isThread(k, d) {
                                if !inRun {
                                    if !runBed.isEmpty { gapTop.append(top) }
                                    runBed.append(t.h[k]); inRun = true
                                } else {
                                    runBed[runBed.count - 1] = min(runBed[runBed.count - 1], t.h[k])
                                }
                                gap = 0; top = -Double.infinity
                            } else {
                                gap += 1; top = max(top, t.h[k])
                                if gap >= 2 { inRun = false }
                            }
                            d += 0.5
                        }
                        return (runBed, gapTop)
                    }
                    // Ein Nebenfaden bekommt seinen Abfluss nur über die
                    // MFD-Teilung aus diesem Lauf; sein eigenes D8-Einzugsgebiet
                    // bleibt klein. Führt eine Zelle abseits des Hauptkanals
                    // schon über D8 `qRef`, ist sie ein anderer Lauf: ein
                    // Zubringer kurz vor dem Zusammenfluss, ein Nachbarlauf im
                    // Fenster oder eine zweite Schlinge desselben Laufs.
                    r.sections.append(stride(from: -reachR, through: reachR + 1e-9, by: 0.5).map { cellAt($0) })
                    r.sectionCenters.append(path[i])
                    let own = scan { k, d in t.area[k] < qRef || abs(d) <= halfW + 1 }
                    var barred = 1
                    for g in own.gapTop.indices
                    where own.gapTop[g] - max(own.bed[g], own.bed[g + 1]) >= barHeight {
                        barred += 1
                    }
                    threads += own.bed.isEmpty ? 1 : barred
                    // Erste Fassung: jede Lücke trennt, jeder Lauf zählt.
                    let raw = scan { _, _ in true }
                    rawThreads += max(1, raw.bed.count); sections += 1
                    courseThreads += max(1, own.bed.count)
                }
                guard sections > 0 else { continue }
                depths.sort()
                r.depth = depths[depths.count / 2]
                r.bankVeg = vegN > 0 ? veg / Double(vegN) : 0
                r.braidIndex = Double(threads) / Double(sections)
                r.mfdThreadIndex = Double(rawThreads) / Double(sections)
                r.courseThreadIndex = Double(courseThreads) / Double(sections)

                // Gürtel-Zuordnung: der Lauf mit den meisten gestempelten Zellen.
                // Die Bogenlänge läuft zwischen Anfang und Ende der längsten
                // in Fließrichtung nicht fallenden Folge getroffener Knoten
                // (Knoten in der Reihenfolge der Abschnittszellen). Kreuzt die
                // D8-Linie einen schlingenden Lauf, steigen die Knoten mit
                // Sprüngen: die Schleifen dazwischen gehören zur Lauflänge,
                // das ist die Sinuosität. Streift sie dagegen über einen
                // Mäanderhals einen anderen Bogen und kehrt zurück, fallen die
                // Knoten danach wieder; dieser Ausflug liegt nicht in der Folge.
                var hits: [Int32: [Int]] = [:]
                for k in path where stampCh[k] >= 0 { hits[stampCh[k], default: []].append(Int(stampNode[k])) }
                r.beltCover = Double(path.filter { stampCh[$0] >= 0 }.count) / Double(c)
                if let best = hits.max(by: { $0.value.count != $1.value.count
                                             ? $0.value.count < $1.value.count : $0.key > $1.key }),
                   2 * best.value.count >= c {
                    let (lo, hi, kept) = longestRising(best.value)
                    if hi - lo >= 4 {
                        r.droppedHits = best.value.count - kept
                        r.rangeTrimmed = lo != best.value.min()! || hi != best.value.max()!
                        let nodes = channels[Int(best.key)].nodes
                        var arc = 0.0
                        for i in (lo + 1)...hi { arc += dist(nodes[i - 1], nodes[i]) }
                        let chord = dist(nodes[lo], nodes[hi])
                        r.sinuosity = chord > 1e-9 ? arc / chord : 1
                        r.beltMatched = true
                        let mob = mobile[Int(best.key)][lo...hi]
                        r.beltMobile = 2 * mob.filter { $0 }.count >= mob.count
                    }
                }

                if !r.beltMatched {
                    // D8-Linie, über ±3 Zellen geglättet: ohne Glättung trägt
                    // schon eine gerade Linie schräg zum Gitter die Treppe als
                    // Sinuosität (bis 1,08 bei 22,5°).
                    func smooth(_ i: Int) -> (Double, Double) {
                        let a = max(0, i - 3), b = min(c - 1, i + 3)
                        var x = 0.0, z = 0.0
                        for k in path[a...b] { x += Double(k % n); z += Double(k / n) }
                        return (x / Double(b - a + 1), z / Double(b - a + 1))
                    }
                    var arc = 0.0, prev = smooth(0)
                    for i in 1..<c {
                        let p = smooth(i)
                        arc += ((p.0 - prev.0) * (p.0 - prev.0) + (p.1 - prev.1) * (p.1 - prev.1)).squareRoot()
                        prev = p
                    }
                    let a = smooth(0)
                    let chord = ((prev.0 - a.0) * (prev.0 - a.0) + (prev.1 - a.1) * (prev.1 - a.1)).squareRoot()
                    r.sinuosity = chord > 1e-9 ? arc / chord : 1
                }

                r.omega = 1000 * 9.81 * r.discharge * r.slope / (vdbWidthCoefficient * r.discharge.squareRoot())
                r.omegaSim = 1000 * 9.81 * r.discharge * r.slope / r.width
                r.lwIndex = r.slope / (lwCoefficient * pow(r.discharge, lwExponent))
                if r.braidIndex >= braidIndexMin { r.observed = .braided }
                else if r.sinuosity > sinuosityMin { r.observed = r.beltMobile ? .meandering : .sinuousFixed }
                else { r.observed = .straight }
                s.reaches.append(r)
            }
        }
        return s
    }

    /// Erstes und letztes Glied und Länge der längsten nicht fallenden
    /// Teilfolge (bei Gleichstand die früheste). O(m²),
    /// m < `reachCells + minReachCells`.
    static func longestRising(_ v: [Int]) -> (Int, Int, Int) {
        var len = [Int](repeating: 1, count: v.count), first = v
        var best = 0
        for i in v.indices {
            for j in 0..<i where v[j] <= v[i] && len[j] + 1 > len[i] {
                len[i] = len[j] + 1; first[i] = first[j]
            }
            if len[i] > len[best] { best = i }
        }
        return (first[best], v[best], len[best])
    }

    /// Fläche unter der ROC-Kurve: Wahrscheinlichkeit, dass ein zufälliger
    /// positiver Abschnitt einen höheren Wert trägt als ein negativer
    /// (Gleichstand halb). 0,5 = keine Trennung, 1 = vollständige.
    static func auc(_ pos: [Double], _ neg: [Double]) -> Double {
        guard !pos.isEmpty, !neg.isEmpty else { return .nan }
        var w = 0.0
        for p in pos { for q in neg { w += p > q ? 1 : (p == q ? 0.5 : 0) } }
        return w / Double(pos.count * neg.count)
    }

    static func median(_ v: [Double]) -> Double {
        // +∞ (W/D bei Tiefe 0) bleibt drin und sortiert ans Ende, wie in der AUC.
        let f = v.filter { !$0.isNaN }.sorted()
        return f.isEmpty ? .nan : f[f.count / 2]
    }
}

/// Messreihe Issue #289 (Produktions-Config, gealterte Welt):
///
///     RS_MEASURE=1 swift test -c release --package-path SimCore \
///         --filter testRiverPatternDiagnostic
///
/// `RS_SEED` beschränkt auf einen Seed, `RS_YEARS` kürzt den Lauf,
/// `RS_BAR_DEPTHS` setzt `RiverPattern.barMinDepths`, `RS_REACHES=1` druckt
/// zusätzlich jeden Abschnitt (für Karten).
final class RiverPatternMeasurements: XCTestCase {
    static let seeds: [UInt32] = [1337, 42, 20]
    static let years: [Double] = [20_000, 50_000, 100_000]

    func testRiverPatternDiagnostic() throws {
        try skipUnlessMeasuring()
        let env = ProcessInfo.processInfo.environment
        let onlySeed = env["RS_SEED"].flatMap { UInt32($0) }
        let maxYear = env["RS_YEARS"].flatMap { Double($0) } ?? 100_000
        let dumpReaches = env["RS_REACHES"] == "1"
        typealias P = RiverPattern
        print(String(format: "\n=== FLUSSMUSTER #289: Schwelle ω_vdB = %.0f W/m² (D50 %.0f mm), Bank ab %.2f Bankvoll-Tiefen ===",
                     P.omegaBraidThreshold, 1000 * P.d50, P.barMinDepths))

        var summary: [String] = [], perClass: [String] = []
        var byYear: [Double: [RiverPattern.Reach]] = [:]
        for seed in Self.seeds where onlySeed == nil || onlySeed == seed {
            let t = Terrain(config: .production, seed: seed, settleYears: SimConfig.productionSettleYears)
            var year = 0.0
            for target in Self.years where target <= maxYear + 1e-6 {
                while year < target - 1e-6 {
                    let dt = min(1000, target - year)
                    t.step(dtYears: dt)
                    year += dt
                }
                let s = P.survey(t)
                byYear[year, default: []] += s.reaches
                let count = { (p: P.Pattern) in s.reaches.filter { $0.observed == p }.count }
                let braided = s.reaches.filter { $0.observed == .braided }
                let single = s.reaches.filter { $0.observed != .braided }
                let hitO = s.reaches.filter { $0.predictedBraidedOmega == ($0.observed == .braided) }.count
                let hitL = s.reaches.filter { $0.predictedBraidedLW == ($0.observed == .braided) }.count
                let tot = max(1, s.reaches.count)
                let line = String(
                    format: "| %d | %.0f | %d | %d / %d | %d | %d | %d | %d | %d | %.0f %% | %.0f %% | %.2f | %.2f | %.2f | %.2f | %.0f %% |",
                    seed, year, s.reaches.count, s.lakeReaches, s.flatReaches,
                    count(.braided), s.reaches.filter { $0.mfdThreadIndex >= P.braidIndexMin }.count,
                    count(.meandering), count(.sinuousFixed), count(.straight),
                    100 * Double(hitO) / Double(tot), 100 * Double(hitL) / Double(tot),
                    P.auc(braided.map(\.omega), single.map(\.omega)),
                    P.auc(braided.map(\.lwIndex), single.map(\.lwIndex)),
                    P.auc(braided.map(\.widthDepth), single.map(\.widthDepth)),
                    P.auc(braided.map { -$0.bankVeg }, single.map { -$0.bankVeg }),
                    100 * Double(s.reaches.filter(\.beltMatched).count) / Double(tot))
                summary.append(line); print(line); flushStdout()
                for p in P.Pattern.allCases {
                    let rs = s.reaches.filter { $0.observed == p }
                    guard !rs.isEmpty else { continue }
                    perClass.append(String(
                        format: "| %d | %.0f | %@ | %d | %.1f | %.4f | %.0f | %.2f | %.0f | %.2f | %.1f | %.2f | %.2f | %.2f | %.0f %% | %.0f %% |",
                        seed, year, p.label, rs.count,
                        P.median(rs.map(\.discharge)), P.median(rs.map(\.slope)),
                        P.median(rs.map(\.width)), P.median(rs.map(\.depth)),
                        P.median(rs.map(\.widthDepth)), P.median(rs.map(\.bankVeg)),
                        P.median(rs.map(\.omega)), P.median(rs.map(\.lwIndex)),
                        P.median(rs.map(\.braidIndex)), P.median(rs.map(\.mfdThreadIndex)),
                        100 * Double(rs.filter(\.predictedBraidedOmega).count) / Double(rs.count),
                        100 * Double(rs.filter(\.predictedBraidedLW).count) / Double(rs.count)))
                }
                if dumpReaches {
                    for r in s.reaches {
                        let k = r.cells[r.cells.count / 2]
                        print(String(format: "REACH %d %.0f %d %d %@ q=%.1f S=%.5f W=%.0f D=%.2f veg=%.2f BI=%.2f mfd=%.2f sin=%.3f cover=%.2f belt=%d mob=%d ω_v=%.1f ω_sim=%.1f lw=%.2f",
                                     seed, year, k % t.cfg.n, k / t.cfg.n, r.observed.label,
                                     r.discharge, r.slope, r.width, r.depth, r.bankVeg, r.braidIndex, r.mfdThreadIndex,
                                     r.sinuosity, r.beltCover, r.beltMatched ? 1 : 0, r.beltMobile ? 1 : 0, r.omega, r.omegaSim, r.lwIndex))
                    }
                }
            }
        }
        print("\n=== FLUSSMUSTER #289: Übersicht ===")
        print("| Seed | Jahr | Abschnitte | Becken / ohne Gefälle | verzweigt | MFD-Fäden ≥ 1,5 | mäandrierend | gewunden, fest | gerade | Treffer ω_v (vdB) | Treffer LW | AUC ω_v | AUC LW | AUC W/D | AUC Bewuchs (niedrig) | Gürtel deckt |")
        print("| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        summary.forEach { print($0) }
        print("\n=== FLUSSMUSTER #289: Mediane je beobachtetem Muster ===")
        print("| Seed | Jahr | Muster | n | Q (m³/s) | S | W (m) | D (m) | W/D | Bewuchs | ω_v (W/m²) | S/S_LW | Fadenzahl | MFD-Fäden | ω_v sagt verzweigt | LW sagt verzweigt |")
        print("| ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        perClass.forEach { print($0) }
        // Anteil verzweigt je ω-Dekade und je Bewuchs-Stufe, über alle Seeds.
        print("\n=== FLUSSMUSTER #289: Anteil verzweigt je ω_v-Dekade (alle Seeds) ===")
        let bins: [(String, Double, Double)] = [("< 1", 0, 1), ("1–10", 1, 10), ("10–100", 10, 100),
                                                ("100–1000", 100, 1000), ("≥ 1000", 1000, .infinity)]
        print("| Jahr | " + bins.map { "ω_v \($0.0)" }.joined(separator: " | ") + " |")
        print("| ---: |" + String(repeating: " ---: |", count: bins.count))
        for year in byYear.keys.sorted() {
            let rs = byYear[year]!
            let cells = bins.map { b -> String in
                let inBin = rs.filter { $0.omega >= b.1 && $0.omega < b.2 }
                guard !inBin.isEmpty else { return "–" }
                let br = inBin.filter { $0.observed == .braided }.count
                return String(format: "%d / %d", br, inBin.count)
            }
            print(String(format: "| %.0f | ", year) + cells.joined(separator: " | ") + " |")
        }
        print("\n=== FLUSSMUSTER #289: Muster je Bewuchs-Stufe (alle Seeds) ===")
        let vbins: [(String, Double, Double)] = [("< 0,2", 0, 0.2), ("0,2–0,5", 0.2, 0.5), ("≥ 0,5", 0.5, 2)]
        print("| Jahr | Bewuchs | n | verzweigt | mäandrierend | gewunden, fest | gerade |")
        print("| ---: | --- | ---: | ---: | ---: | ---: | ---: |")
        for year in byYear.keys.sorted() {
            let rs = byYear[year]!
            for b in vbins {
                let inBin = rs.filter { $0.bankVeg >= b.1 && $0.bankVeg < b.2 }
                guard !inBin.isEmpty else { continue }
                let c = P.Pattern.allCases.map { p in inBin.filter { $0.observed == p }.count }
                print(String(format: "| %.0f | %@ | %d | %d | %d | %d | %d |",
                             year, b.0, inBin.count, c[0], c[1], c[2], c[3]))
            }
        }
        // Gepoolt über alle Seeds und Jahre: die Zahlen der Kurzfassung.
        let all = byYear.keys.sorted().flatMap { byYear[$0]! }
        print("\n=== FLUSSMUSTER #289: gepoolt (alle Seeds und Jahre, \(all.count) Abschnitte) ===")
        print("| Muster | n | Q (m³/s) | S | ω_v (W/m²) | ω_sim (W/m²) | W/D | Bewuchs | Fadenzahl | MFD-Fäden |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        for p in P.Pattern.allCases {
            let rs = all.filter { $0.observed == p }
            guard !rs.isEmpty else { continue }
            print(String(format: "| %@ | %d | %.0f | %.4f | %.0f | %.0f | %.0f | %.2f | %.2f | %.2f |",
                         p.label, rs.count, P.median(rs.map(\.discharge)), P.median(rs.map(\.slope)),
                         P.median(rs.map(\.omega)), P.median(rs.map(\.omegaSim)), P.median(rs.map(\.widthDepth)), P.median(rs.map(\.bankVeg)),
                         P.median(rs.map(\.braidIndex)), P.median(rs.map(\.mfdThreadIndex))))
        }
        let slopes = { (p: P.Pattern) in all.filter { $0.observed == p }.map(\.slope) }
        let mob = all.filter(\.beltMobile)
        let mobSin = mob.filter { $0.sinuosity > P.sinuosityMin }, mobStraight = mob.filter { $0.sinuosity <= P.sinuosityMin }
        let tot = Double(max(1, all.count))
        print(String(format: "P(S mäandrierend < S gerade) = %.2f, P(S mäandrierend < S gewunden, fest) = %.2f",
                     P.auc(slopes(.straight), slopes(.meandering)), P.auc(slopes(.sinuousFixed), slopes(.meandering))))
        print(String(format: "mobil gedeckt: %d, davon Sinuosität > %.1f: %d; Median-Gefälle mobil %.4f (Sinuosität ≤ %.1f) / %.4f (> %.1f)",
                     mob.count, P.sinuosityMin, mobSin.count, P.median(mobStraight.map(\.slope)), P.sinuosityMin,
                     P.median(mobSin.map(\.slope)), P.sinuosityMin))
        print(String(format: "über ω_vdB (ω_v): %.0f %%, über Leopold-Wolman: %.0f %%, Tiefe 0: %d, max ω_v %.0f W/m², max S %.4f",
                     100 * Double(all.filter(\.predictedBraidedOmega).count) / tot,
                     100 * Double(all.filter(\.predictedBraidedLW).count) / tot,
                     all.filter { $0.depth == 0 }.count,
                     all.map(\.omega).max() ?? 0, all.map(\.slope).max() ?? 0))
        print(String(format: "Fadenindex ≥ %.1f: MFD-Fäden %d, nur Laufkriterium %d, Lauf- und Bankkriterium %d",
                     P.braidIndexMin, all.filter { $0.mfdThreadIndex >= P.braidIndexMin }.count,
                     all.filter { $0.courseThreadIndex >= P.braidIndexMin }.count,
                     all.filter { $0.braidIndex >= P.braidIndexMin }.count))
        print(String(format: "Gürtel zugeordnet: %d; mit verworfenen Knoten (Ausflug): %d (%d Knoten); Bereich ≠ min…max: %d",
                     all.filter(\.beltMatched).count, all.filter { $0.droppedHits > 0 }.count,
                     all.reduce(0) { $0 + $1.droppedHits }, all.filter(\.rangeTrimmed).count))
        print("=== ENDE FLUSSMUSTER ===\n")
    }
}
