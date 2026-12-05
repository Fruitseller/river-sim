import XCTest
import Foundation
@testable import SimCore

// Mäanderform und -migration gegen Felddaten (Issue #290). Verteilungen statt
// der Mittelwerte von `ZielbildMetrics` (Paket B): je Bogen λ/W, Sinuosität χ,
// breiten-normierte Krümmung C = W/R, je Knoten die breiten-normierte
// Migrationsrate, getrennt nach Uferbewuchs. Vergleichsgrößen und ihre
// Definitionen: Finotello et al. 2024 (Nat. Commun. 15:1968), Messreihe und
// Einordnung: docs/zielbild-measurements.md § Mäanderform gegen Felddaten.
// Reine Messung, keine Physik.
enum MeanderFieldMetrics {
    /// Schwelle der breiten-normierten Krümmung, ab der Migration im Feld
    /// sättigt (Finotello 2024: „C < 0.3 for convenience", aus 0,25–0,5).
    static let saturationC = 0.3

    /// Uferbewuchs-Klasse aus `Terrain.riparianVeg` (Mittel des Auwald-veg
    /// im Ufer-Streifen, 0…1). Dieselben Zahlen wie Finotellos NDVI-Klassen
    /// (≤ 0,2 / ≤ 0,4 / darüber), aber eine andere Größe: nur die Gliederung
    /// ist übernommen, nicht die Skala.
    static func vegClass(_ v: Double) -> Int { v <= 0.2 ? 0 : (v <= 0.4 ? 1 : 2) }
    static let vegNames = ["kahl (≤ 0,2)", "halb (0,2–0,4)", "Auwald (> 0,4)"]

    /// Ein Halbbogen zwischen zwei Wendepunkten (Finotello: „half meander").
    struct Bend {
        var widthCells: Double
        /// Bogenlänge / Kanalbreite (ℓ), Luftlinie / Kanalbreite (L).
        var intrinsic: Double, cartesian: Double
        /// χ = ℓ/L.
        var sinuosity: Double { cartesian > 1e-9 ? intrinsic / cartesian : 1 }
        /// Auslenkung / Breite.
        var amplitude: Double
        /// Breiten-normierte Krümmung: Mittel und Scheitel (Maximum) über den Bogen.
        var meanC: Double, apexC: Double
        /// Volle Welle (Luftlinie über drei Wendepunkte) / Breite, nil am Laufende.
        var fullWavelength: Double?
        var veg: Double
    }

    /// Migrationsprobe je Knoten: |C|, Migrationsrate je Jahr in Kanalbreiten.
    struct MigrationPoint { var c: Double; var rate: Double; var veg: Double; var run: Int }

    /// Mobile Abschnitte wie `ZielbildMetrics.beltAll` (≥ `minNodes` Knoten).
    static func reaches(_ t: Terrain, minNodes: Int = 40) -> [(ci: Int, range: Range<Int>)] {
        t.meander.channels.indices.compactMap { ci in
            guard let r = ZielbildMetrics.lowlandReach(t, t.meander.channels[ci]), r.count >= minNodes else { return nil }
            return (ci, r)
        }
    }

    static func widths(_ t: Terrain, _ ch: RiverChannel, _ r: Range<Int>) -> [Double] {
        r.map { MeanderState.beltWidthCells(discharge: ch.discharge[$0], config: t.cfg) }
    }

    /// Krümmung wie `ZielbildMetrics.belt` (±1 mittlere Kanalbreite geglättet;
    /// Finotello: Savitzky–Golay über 21 Punkte bei W/10 Abstand, also ±1 W).
    static func curvature(_ t: Terrain, _ nodes: [MeanderNode], meanWidth: Double) -> [Double] {
        ZielbildMetrics.smoothedCurvature(
            nodes, window: max(2, Int((meanWidth / max(1e-6, t.cfg.meanderNodeSpacing)).rounded())))
    }

    /// Halbbögen aller mobilen Abschnitte. Wendepunkte wie Paket B
    /// (`ZielbildMetrics.bends`: flache Halbwellen unter ½ Breite verschmelzen —
    /// Finotellos Tiefpass löscht dieselben „spurious inflection points").
    static func bends(_ t: Terrain) -> [Bend] {
        var out: [Bend] = []
        for (ci, r) in reaches(t) {
            let ch = t.meander.channels[ci]
            let nodes = Array(ch.nodes[r]), w = widths(t, ch, r)
            let wMean = w.reduce(0, +) / Double(w.count)
            let curv = curvature(t, nodes, meanWidth: wMean)
            let infl = ZielbildMetrics.bends(nodes, curv: curv, width: wMean).inflections
            guard infl.count >= 2 else { continue }
            for k in 0..<(infl.count - 1) {
                let i0 = infl[k], i1 = infl[k + 1]
                guard i1 > i0 + 1 else { continue }
                let b = w[i0...i1].reduce(0, +) / Double(i1 - i0 + 1)
                var arc = 0.0, amp = 0.0, sumC = 0.0, maxC = 0.0, veg = 0.0
                let a = nodes[i0], e = nodes[i1]
                let dx = e.x - a.x, dz = e.z - a.z, l = (dx * dx + dz * dz).squareRoot()
                for i in i0...i1 {
                    if i > i0 { arc += dist(nodes[i - 1], nodes[i]) }
                    let p = nodes[i]
                    amp = max(amp, l > 1e-9 ? abs((p.x - a.x) * dz - (p.z - a.z) * dx) / l : 0)
                    let c = abs(curv[i]) * w[i]
                    sumC += c; maxC = max(maxC, c)
                    veg += t.riparianVegAt(p.x, p.z)
                }
                let cnt = Double(i1 - i0 + 1)
                let full: Double? = k + 2 < infl.count ? dist(nodes[i0], nodes[infl[k + 2]]) / b : nil
                out.append(Bend(widthCells: b, intrinsic: arc / b, cartesian: l / b,
                                amplitude: amp / b,
                                meanC: sumC / cnt, apexC: maxC, fullWavelength: full, veg: veg / cnt))
            }
        }
        return out
    }

    /// Migration über `dt` Jahre auf einer KOPIE der Welt (die Haupt-Trajektorie
    /// bleibt die 1000-Jahr-Taktung von Paket B). Der erste Schritt (`dt`) nimmt
    /// die fällige Kopplung an das D8-Netz mit (`beltCouplingStep`: nach einem
    /// 1000-Jahr-Schritt steht der Übertrag auf 1000), erst danach wird
    /// gemessen: zwischen A und B liegt keine Kopplung, nur Migration und
    /// Cutoffs. Je Knoten in A: Abstand zum nächsten Segment desselben Laufs in
    /// B (Finotello: dynamic time warping, s. Doku), Knoten über 2 Breiten
    /// (abgeschnürte Schlinge) fallen heraus. Krümmung aus A.
    /// Rückgabe: Punkte, je Lauf die Verschiebung (Breiten), um die die
    /// Migration der Krümmung stromab folgt (Finotello Δ_CM, bereits
    /// angewandt), die Zahl der Läufe ohne bestimmbaren Versatz und ob die
    /// Stützstelle wegen abweichender Laufzahl oder einer Kopplung zwischen A
    /// und B ganz verworfen wurde.
    /// `dt` muss unter `meanderBeltCouplingYears` liegen: sonst koppelt auch
    /// der zweite Schritt, `coupleBeltToDrainage` ordnet die Läufe neu, und
    /// die Paarung über den Index `ci` maße gegen fremde Läufe.
    static func migration(_ world: Terrain, dt: Double, runBase: Int)
        -> (points: [MigrationPoint], lagWidths: [Double], skippedRuns: Int, mismatch: Bool, cutoffNodes: Int) {
        precondition(dt < world.cfg.meanderBeltCouplingYears, "RS_MIG_DT muss unter dem Kopplungstakt liegen")
        let state = world.state
        let t = Terrain(allocating: world.cfg, seed: state.seed)
        t.restore(state)
        t.step(dtYears: dt)
        // Zweite Bedingung neben `dt` < Takt: der Übertrag nach dem ersten
        // Schritt muss unter dem Takt liegen, sonst koppelt auch der zweite
        // (anderes Schrittmuster des Aufrufers). Direkt geprüft statt aus der
        // 1000-Jahr-Taktung von Paket B gefolgert.
        guard t.state.beltCouplingCarry < t.cfg.meanderBeltCouplingYears else {
            return ([], [], 0, true, 0)
        }
        let before = t.meander.channels
        let runsA = reaches(t)
        var curvA: [Int: (range: Range<Int>, c: [Double], w: [Double])] = [:]
        for (ci, r) in runsA {
            let w = widths(t, before[ci], r)
            let c = curvature(t, Array(before[ci].nodes[r]), meanWidth: w.reduce(0, +) / Double(w.count))
            curvA[ci] = (r, c, w)
        }
        // Bewuchs aus der Haupt-Welt (1000-Jahr-Takt) wie bei den Bögen: nach
        // dem kurzen Schritt der Kopie ist der vom Gürtel gestörte Ufersaum
        // noch kahl (Relaxation über `dt`), nach 1000 Jahren nachgewachsen —
        // die Klasse hinge sonst an `dt`, nicht am Ort.
        let vegA = runsA.map { (ci, r) in r.map { world.riparianVegAt(before[ci].nodes[$0].x, before[ci].nodes[$0].z) } }
        t.step(dtYears: dt)
        let after = t.meander.channels
        guard after.count == before.count else { return ([], [], 0, true, 0) }
        // Zwischen A und B abgeschnürte Schlingen (im zweiten Schritt neu:
        // Alter unter `dt`, der Schritt altert die vorhandenen zuerst um `dt`).
        // A-Knoten bis 1 Breite an so einem Altarm — die Schlinge selbst und
        // ihr Hals — fallen heraus: ihr Abstand zur Abkürzung ist ein Sprung
        // von 0,5–2 Breiten, keine Migration, und läge in den engen Bögen
        // (Review #300). Die 2-W-Schranke unten fängt nur die Schlingenmitte.
        let newOxbows = t.meander.oxbows.indices
            .filter { t.meander.oxbowAge[$0] < dt && t.meander.oxbows[$0].count >= 2 }
            .map { t.meander.oxbows[$0] }
        var cutoffNodes = 0
        var points: [MigrationPoint] = [], lags: [Double] = [], skipped = 0
        for (k, (ci, r)) in runsA.enumerated() {
            let a = before[ci].nodes, b = after[ci].nodes
            guard let ca = curvA[ci], a.count >= 2, b.count >= 2 else { continue }
            let nodes = Array(a[r])
            // Migration je A-Knoten: Abstand zur B-Linie (gleicher Lauf). Das
            // ist der Abstand der beiden Linien an DIESER Stelle; die Richtung
            // (A → B) hält die Krümmung am selben Knoten.
            var m = [Double](repeating: .nan, count: nodes.count)
            for (j, p) in nodes.enumerated() {
                let nearCutoff = newOxbows.contains { ox in
                    (1..<ox.count).contains { segDist(p, ox[$0 - 1], ox[$0]) <= ca.w[j] }
                }
                if nearCutoff { cutoffNodes += 1; continue }
                var best = Double.infinity
                for s in 1..<b.count { best = min(best, segDist(p, b[s - 1], b[s])) }
                if best <= 2 * ca.w[j] { m[j] = best }
            }
            // Migration wie die Krümmung über ±1 Breite glätten (Finotello:
            // derselbe Savitzky–Golay-Filter wie für C).
            let wMean = ca.w.reduce(0, +) / Double(ca.w.count)
            let win = max(2, Int((wMean / max(1e-6, t.cfg.meanderNodeSpacing)).rounded()))
            var ms = m
            for j in m.indices {
                let lo = max(0, j - win), hi = min(m.count - 1, j + win)
                let v = m[lo...hi].filter { !$0.isNaN }
                ms[j] = m[j].isNaN || v.isEmpty ? .nan : v.reduce(0, +) / Double(v.count)
            }
            // Versatz Krümmung → Migration: die Verschiebung (0 … 3 Breiten
            // stromab) mit der größten Korrelation von |C| und M.
            let absC = ca.c.indices.map { abs(ca.c[$0]) * ca.w[$0] }
            var bestLag = 0, bestCorr = -Double.infinity
            for lag in 0...min(nodes.count / 4, 3 * win) {
                var xs: [Double] = [], ys: [Double] = []
                for j in 0..<(nodes.count - lag) where !ms[j + lag].isNaN { xs.append(absC[j]); ys.append(ms[j + lag]) }
                guard xs.count >= 10 else { continue }
                let corr = pearson(xs, ys)
                if corr > bestCorr { bestCorr = corr; bestLag = lag }
            }
            // Kein Versatz mit mindestens 10 Paaren (kurzer Lauf, viele Knoten
            // über der 2-W-Schranke): der Lauf fällt ganz heraus, statt mit
            // Versatz 0 falsch gepaart in die Statistik zu gehen.
            guard bestCorr > -.infinity else { skipped += 1; continue }
            lags.append(Double(bestLag) * t.cfg.meanderNodeSpacing / wMean)
            for j in 0..<(nodes.count - bestLag) where !ms[j + bestLag].isNaN {
                points.append(MigrationPoint(c: absC[j], rate: ms[j + bestLag] / ca.w[j + bestLag] / dt,
                                             veg: vegA[k][j], run: runBase + k))
            }
        }
        return (points, lags, skipped, false, cutoffNodes)
    }

    static func segDist(_ p: MeanderNode, _ a: MeanderNode, _ b: MeanderNode) -> Double {
        let dx = b.x - a.x, dz = b.z - a.z, l2 = dx * dx + dz * dz
        let s = l2 > 1e-12 ? max(0, min(1, ((p.x - a.x) * dx + (p.z - a.z) * dz) / l2)) : 0
        let ex = a.x + s * dx - p.x, ez = a.z + s * dz - p.z
        return (ex * ex + ez * ez).squareRoot()
    }

    static func pearson(_ x: [Double], _ y: [Double]) -> Double {
        let n = Double(x.count), mx = x.reduce(0, +) / n, my = y.reduce(0, +) / n
        var sxy = 0.0, sxx = 0.0, syy = 0.0
        for i in x.indices { sxy += (x[i] - mx) * (y[i] - my); sxx += (x[i] - mx) * (x[i] - mx); syy += (y[i] - my) * (y[i] - my) }
        return sxx > 0 && syy > 0 ? sxy / (sxx * syy).squareRoot() : 0
    }

    /// Quantil `q` (0…1) einer Liste (linear interpoliert).
    static func quantile(_ v: [Double], _ q: Double) -> Double {
        guard !v.isEmpty else { return .nan }
        let s = v.sorted(), x = q * Double(s.count - 1), i = Int(x), f = x - Double(i)
        return i + 1 < s.count ? s[i] * (1 - f) + s[i + 1] * f : s[i]
    }

    /// Kleinste Quadrate y = α + β·x.
    static func fit(_ x: [Double], _ y: [Double]) -> (alpha: Double, beta: Double)? {
        guard x.count >= 2 else { return nil }
        let n = Double(x.count), mx = x.reduce(0, +) / n, my = y.reduce(0, +) / n
        var sxy = 0.0, sxx = 0.0
        for i in x.indices { sxy += (x[i] - mx) * (y[i] - my); sxx += (x[i] - mx) * (x[i] - mx) }
        guard sxx > 0 else { return nil }
        return (my - sxy / sxx * mx, sxy / sxx)
    }
}

final class MeanderFieldTests: XCTestCase {
    /// Mäanderform und -migration als Verteilungen gegen Felddaten (#290).
    ///
    ///     RS_MEASURE=1 swift test -c release --package-path SimCore \
    ///         --filter testMeanderFieldDistributionDiagnostic
    ///
    /// Produktions-Config mit Einlauf, Stützstellen wie das Paket-B-Zeitmittel
    /// (`ZielbildMetrics.meanderWindows`, alle 2000 Jahre, 1000-Jahr-Schritte).
    /// `RS_SEEDS` (Komma-Liste, Standard: Matrix-Seeds), `RS_YEARS` (letztes
    /// Jahr), `RS_MIG_DT` (Migrations-Intervall, Standard 50 Jahre).
    func testMeanderFieldDistributionDiagnostic() throws {
        try skipUnlessMeasuring()
        typealias M = MeanderFieldMetrics
        let env = ProcessInfo.processInfo.environment
        var seeds = ZielbildBaseline.seeds
        if let raw = env["RS_SEEDS"] {
            let parts = raw.split(separator: ",", omittingEmptySubsequences: false)
                .map { $0.trimmingCharacters(in: .whitespaces) }
            let parsed = parts.compactMap { UInt32($0) }
            guard !parts.isEmpty, parsed.count == parts.count else {
                XCTFail("RS_SEEDS enthält ungültige oder leere Einträge: \(raw)")
                return
            }
            seeds = parsed
        }
        let maxYear = env["RS_YEARS"].flatMap(Double.init) ?? 100_000
        let migDt = env["RS_MIG_DT"].flatMap(Double.init) ?? 50
        try XCTSkipUnless(migDt < SimConfig.production.meanderBeltCouplingYears,
                          "RS_MIG_DT muss unter meanderBeltCouplingYears liegen (keine Kopplung zwischen A und B)")
        var runsTotal = 0, runsNoLag = 0, samplesMismatch = 0, cutoffNodes = 0
        let windows = ZielbildMetrics.meanderWindows.filter { $0.lowerBound <= maxYear }
        var bends = [[MeanderFieldMetrics.Bend]](repeating: [], count: windows.count)
        var points = [[MeanderFieldMetrics.MigrationPoint]](repeating: [], count: windows.count)
        var lags = [[Double]](repeating: [], count: windows.count)
        var runBase = 0
        for seed in seeds {
            let t = Terrain(config: .production, seed: seed, settleYears: SimConfig.productionSettleYears)
            let end = min(maxYear, windows.map(\.upperBound).max() ?? 0)
            while t.years < end - 1e-6 {
                t.step(dtYears: min(1000, end - t.years))
                let y = t.years.rounded()
                guard abs(t.years - y) < 1e-6,
                      y.truncatingRemainder(dividingBy: ZielbildMetrics.meanderSampleYears) == 0 else { continue }
                let hits = windows.indices.filter { windows[$0].contains(y) }
                guard !hits.isEmpty else { continue }
                let b = M.bends(t)
                let mig = M.migration(t, dt: migDt, runBase: runBase)
                runBase += 1000
                runsTotal += mig.lagWidths.count + mig.skippedRuns
                runsNoLag += mig.skippedRuns
                if mig.mismatch { samplesMismatch += 1 }
                cutoffNodes += mig.cutoffNodes
                for w in hits { bends[w] += b; points[w] += mig.points; lags[w] += mig.lagWidths }
                print("FIELD s\(seed) Jahr \(Int(y)): \(b.count) Halbbögen, \(mig.points.count) Migrationsknoten, "
                      + "\(mig.lagWidths.count) Läufe, \(mig.skippedRuns) ohne Versatz"
                      + (mig.mismatch ? ", VERWORFEN (Kopplung oder Laufzahl A ≠ B)" : ""))
            }
        }
        func q(_ v: [Double], _ f: String = "%.2f") -> String {
            v.isEmpty ? "–" : [0.1, 0.25, 0.5, 0.75, 0.9].map { String(format: f, M.quantile(v, $0)) }.joined(separator: " / ")
        }
        func pct(_ v: [Double], _ p: (Double) -> Bool) -> String {
            v.isEmpty ? "–" : String(format: "%.0f %%", 100 * Double(v.filter(p).count) / Double(v.count))
        }
        print("\n=== MÄANDERFORM GEGEN FELDDATEN (#290), Seeds \(seeds.map(String.init).joined(separator: ",")), Migration über \(Int(migDt)) J. ===")
        for (w, win) in windows.enumerated() {
            print("\n--- Fenster \(Int(win.lowerBound))–\(Int(win.upperBound)) ---")
            print("| Bewuchs | Halbbögen | χ (Q10/Q25/Med/Q75/Q90) | χ > 2 | ℓ/W | L/W (halb) | λ/W (voll) | A/W | C Mittel je Bogen | C Scheitel | C̄ > 0,3 | C Scheitel > 0,3 |")
            print("| --- | ---: | --- | ---: | --- | --- | --- | --- | --- | --- | ---: | ---: |")
            for cls in [nil, 0, 1, 2] as [Int?] {
                let bs = bends[w].filter { cls == nil || M.vegClass($0.veg) == cls! }
                let chi = bs.map(\.sinuosity), mc = bs.map(\.meanC), ac = bs.map(\.apexC)
                print("| \(cls.map { M.vegNames[$0] } ?? "alle") | \(bs.count) | \(q(chi)) | \(pct(chi) { $0 > 2 }) | "
                      + "\(q(bs.map(\.intrinsic), "%.1f")) | \(q(bs.map(\.cartesian), "%.1f")) | "
                      + "\(q(bs.compactMap(\.fullWavelength), "%.1f")) | \(q(bs.map(\.amplitude))) | \(q(mc)) | \(q(ac)) | "
                      + "\(pct(mc) { $0 > M.saturationC }) | \(pct(ac) { $0 > M.saturationC }) |")
            }
            let lag = lags[w]
            print("\nVersatz Krümmung → Migration (Breiten stromab, je Lauf): \(q(lag))")
            print("| Bewuchs | Knoten | M_R je Jahr (Q10/Q25/Med/Q75/Q90) | |C| je Knoten Med | |C| > 0,3 | α50 / β50 (C ≤ 0,3) | α95 / β95 (C ≤ 0,3) | β50 / β95 (C > 0,3) |")
            print("| --- | ---: | --- | ---: | ---: | --- | --- | --- |")
            for cls in [nil, 0, 1, 2] as [Int?] {
                let ps = points[w].filter { cls == nil || M.vegClass($0.veg) == cls! }
                guard !ps.isEmpty else { print("| \(cls.map { M.vegNames[$0] } ?? "alle") | 0 | – | – | – | – | – | – |"); continue }
                // m = M_R / Mittel des Laufs (Finotello Abb. 4c), gebinnt nach C
                // in gleich großen Klassen, je Klasse Median und 95. Perzentil.
                var mean: [Int: (Double, Int)] = [:]
                for p in points[w] { let o = mean[p.run] ?? (0, 0); mean[p.run] = (o.0 + p.rate, o.1 + 1) }
                let rows = ps.compactMap { p -> (Double, Double)? in
                    guard let o = mean[p.run], o.0 > 0 else { return nil }
                    return (p.c, p.rate / (o.0 / Double(o.1)))
                }.sorted { $0.0 < $1.0 }
                // Grenzen über rows.count · k / nb: kein Rest fällt heraus (er
                // läge, nach C sortiert, immer am oberen Ende).
                let nb = min(24, rows.count / 20)
                var bc: [Double] = [], b50: [Double] = [], b95: [Double] = []
                for k in 0..<nb {
                    let s = rows[(rows.count * k / nb)..<(rows.count * (k + 1) / nb)]
                    bc.append(M.quantile(s.map(\.0), 0.5)); let ms = s.map(\.1)
                    b50.append(M.quantile(ms, 0.5)); b95.append(M.quantile(ms, 0.95))
                }
                func reg(_ y: [Double], low: Bool) -> (alpha: Double, beta: Double)? {
                    let idx = bc.indices.filter { low ? bc[$0] <= M.saturationC : bc[$0] > M.saturationC }
                    return M.fit(idx.map { bc[$0] }, idx.map { y[$0] })
                }
                func ab(_ r: (alpha: Double, beta: Double)?) -> String {
                    r.map { String(format: "%.2f / %.2f", $0.alpha, $0.beta) } ?? "–"
                }
                let hi50 = reg(b50, low: false), hi95 = reg(b95, low: false)
                let cs = ps.map(\.c)
                print("| \(cls.map { M.vegNames[$0] } ?? "alle") | \(ps.count) | \(q(ps.map(\.rate), "%.4f")) | "
                      + String(format: "%.2f", M.quantile(cs, 0.5)) + " | \(pct(cs) { $0 > M.saturationC }) | "
                      + "\(ab(reg(b50, low: true))) | \(ab(reg(b95, low: true))) | "
                      + "\(hi50.map { String(format: "%.2f", $0.beta) } ?? "–") / \(hi95.map { String(format: "%.2f", $0.beta) } ?? "–") |")
                if cls == nil {
                    print("Klassen (Median C → m50 / m95): " + bc.indices.map {
                        String(format: "%.2f→%.2f/%.2f", bc[$0], b50[$0], b95[$0]) }.joined(separator: "  "))
                }
            }
        }
        print("Läufe gemessen \(runsTotal - runsNoLag) von \(runsTotal), ohne Versatz \(runsNoLag); "
              + "Stützstellen verworfen (Kopplung oder Laufzahl A ≠ B): \(samplesMismatch); "
              + "Knoten an neuen Altarmen verworfen: \(cutoffNodes)")
        print("=== ENDE FELDDATEN ===\n")
    }
}
