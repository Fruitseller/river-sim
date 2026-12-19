import XCTest
@testable import SimCore

// Was tut `braidPass` auf den Abschnitten der Flussmuster-Messung (Issue #304,
// Schritt 1)? Die Messung aus #289 (`RiverPattern.swift`) fand auf keinem von
// 309 Abschnitten Fäden mit einer Bank dazwischen, auch nicht auf den steilen,
// energiereichen. Offen blieb, ob `braidPass` dort keine Bänke baut, ob ein
// Deckel (`braidBarHeight`, Scour-Deckel) ihn aufhält oder ob die Bänke
// schmaler als eine Zelle bleiben. Reine Messung, ändert keinen Sim-Zustand.
// Befund: `docs/river-pattern-measurements.md` § Was `braidPass` baut.
//
// INSTRUMENTIERUNG VON AUSSEN. Der Mess-Haken `SimProfile.onPassEnd` sieht die
// Höhe vor und nach `braidPass` im selben Schritt; dazu die Fracht `qs`, die
// der Pass je Zelle hinterlässt. Gate, Deckel und Kapazität liest der Lauf aus
// diesen Feldern zurück, statt den Pass umzubauen:
//
// * Gate: dieselbe Bedingung wie Pass 1a im `braidPass` (Land, `areaMFD` ≥
//   `braidMinCells`, Wassersäule `hf − h` < 0,015).
// * Bank-Deckel: Ablagerung bis genau `hf + braidBarHeight`.
// * Scour-Deckel: Abtrag genau 0,5 · (h − tiefster Empfänger), Empfänger = die
//   Nachbarn mit tieferem `hf` (wie im Pass). Die tieferen Nachbarn besucht der
//   Pass erst NACH der Zelle, ihr `h` ist also das von vor dem Pass.
// * Kapazität: wo kein Deckel greift, ist die Höhenänderung genau
//   Fracht − Kapazität (Ablagerung) bzw. (Fracht − Kapazität) · vegDamp
//   (Abtrag). Daraus folgt das Verhältnis Fracht/Kapazität je Zelle.
// * Kein Empfänger: hat eine aktive Zelle keinen Nachbarn mit tieferem `hf`
//   (gefüllte Fläche, `priorityFlood` ohne Epsilon) oder ist die Summe der
//   MFD-Gewichte 0, nimmt der Pass den Seespiegel-Zweig (`nbCnt == 0 ||
//   wsum <= 0` in Pass 1b): keine Kapazität, kein Scour-Deckel, Ablagerung
//   `min(qin, hf − h)`, also nie über `hf`. Diese Zellen zählt der Lauf eigens
//   und nimmt sie aus Fracht/Kapazität und aus „unverändert“ heraus
//   (Review zu #313).
//
// NEU GEHOBEN gegen AUFGESTOCKT. Fast die Hälfte der aktiven Kanalzellen liegt
// schon vor dem Pass über `hf` (der Gürtel-Stempel hebt sie, s. `aboveByPass`).
// „Neu gehoben“ heißt h0 ≤ hf < h1: erst `braidPass` bringt die Zelle über den
// Spiegel. „Aufgestockt“ heißt hf < h0 < h1: die Zelle lag schon darüber, der
// Pass legt nur drauf. Bänke (Bankbreite, Mittelbank, Bank zwischen Fäden)
// zählen nur aus NEU gehobenen Zellen, weil die Frage ist, welche Bänke
// `braidPass` selbst baut; eine aufgestockte Gürtel-Kante wäre sonst eine Bank
// des Passes (Review zu #313). Zum Vergleich druckt der Lauf die Querschnitte
// mit Bank zwischen Fäden auch mit aufgestockten Zellen.
enum BraidReach {
    /// Gefälle-Klassen (Sohlgefälle im Physik-Maßstab, wie `RiverPattern.Reach.slope`).
    static let slopeBins: [(label: String, lo: Double, hi: Double)] = [
        ("< 1 %", 0, 0.01), ("1–2 %", 0.01, 0.02), ("2–4 %", 0.02, 0.04), ("≥ 4 %", 0.04, .infinity),
    ]

    /// Zustand um `braidPass` in EINEM Schritt.
    struct Capture {
        var h0: [Double]      // vor dem Pass
        var h1: [Double]      // nach dem Pass
        var hf: [Double]
        var areaMFD: [Double]
        var qin: [Double]     // angekommene Fracht je Zelle (`qs` nach dem Pass)
        var vegDamp: [Double]
        /// Je Pass zwischen Abflussfeld und `braidPass`: Zahl der Zellen, die
        /// das Gate des Passes erfüllen und über `hf` liegen, nach dem Pass.
        var aboveByPass: [(pass: String, cells: Int)] = []
    }

    /// Zähler je Abschnitt, Kanal = Querschnittspunkte mit |d| ≤ halbe Breite + 1.
    struct Stats {
        var channel = 0, active = 0, lowArea = 0, pond = 0, sea = 0
        var deposit = 0, depositBarCapped = 0
        var erode = 0, erodeScourCapped = 0, unchanged = 0
        /// Aktive Zellen ohne Empfänger (Seespiegel-Zweig des Passes, s. Kopf),
        /// davon mit Ablagerung. Sie stehen in KEINER der drei Klassen
        /// Ablagerung/Abtrag/unverändert; ihre Ablagerung zählt aber in
        /// `sumDeposit` mit.
        var noOutlet = 0, noOutletDeposit = 0
        /// Unveränderte aktive Zellen, an denen ein Deckel schon bei 0 steht:
        /// Bank schon auf `hf + braidBarHeight` (Ablagerung 0) bzw. kein
        /// Empfänger mit tieferem `hf` liegt auch in `h` tiefer (Scour 0).
        /// Das sind ZUSTÄNDE, keine Ursachen: der Lauf weiß nicht, welchen
        /// Zweig der Pass genommen hat, beide können auf dieselbe Zelle
        /// zutreffen (nicht disjunkt). Ohne Zuordnung bleiben in „unverändert“
        /// Zellen mit `vegDamp == 0` und eisgesperrte Zellen (`underIce`, dort
        /// gibt `Bed.deposit/erode` 0 zurück). Review zu #313.
        var unchangedBankFull = 0, unchangedNoScour = 0
        /// Σ Höhenänderung durch `braidPass` im Kanal (Sim-Höhe), getrennt.
        var sumDeposit = 0.0, sumErode = 0.0
        /// Σ Höhenänderung der restlichen Pässe des Schritts auf den Zellen,
        /// auf die `braidPass` abgelagert hat.
        var sumLaterOnDeposit = 0.0
        /// Vom Pass neu über den Spiegel gehoben (h0 ≤ hf < h1) bzw.
        /// aufgestockt (hf < h0 < h1), und wie viele davon am Schrittende noch
        /// über `hf` liegen.
        var newAbove = 0, newAboveAtEnd = 0, toppedUp = 0, toppedUpAtEnd = 0
        /// Σ Höhe über dem Spiegel, die der Pass neu schafft (h1 − hf) bzw.
        /// aufstockt (h1 − h0), Sim-Höhe.
        var sumRiseNew = 0.0, sumRiseTopped = 0.0
        var maxAboveNew = 0.0, maxAboveTopped = 0.0
        /// Breite der zusammenhängenden Läufe (Zellen) NEU gehobener Zellen je
        /// Querschnitt (Lauf berührt den Kanal).
        var barWidths: [Int] = []
        /// Fracht/Kapazität je Kanalzelle ohne Deckel.
        var loadRatio: [Double] = []
        /// Angekommene Fracht je aktiver Kanalzelle (Sim-Höhe).
        var qin: [Double] = []
        /// Aktive Kanalzellen, die schon VOR dem Pass über `hf` lagen (die
        /// Pässe zwischen `computeFlow` und `braidPass` heben sie, z. B. der
        /// Gürtel-Stempel).
        var aboveBefore = 0
        /// Inaktive Kanalzellen (Gate zu), auf die der Pass Fracht schüttet
        /// (Pass 3, bis `hf + braidDeltaCeiling`), und Σ davon.
        var inactiveDeposit = 0, sumInactiveDeposit = 0.0
        /// Breite des aktiven Bands je Querschnitt (Zellen).
        var activeBand: [Int] = []
        /// Gehobene Läufe mit aktiven Zellen auf BEIDEN Seiten (Mittelbank),
        /// ihre Höhe über der höheren Flanke (Sim-Höhe) und wie viele davon die
        /// Bankhöhe des Faden-Kriteriums aus #289 erreichen.
        var midBars = 0, midBarsMeetCriterion = 0
        /// Davon mit Fäden auf beiden Seiten im Sinn von #289 (`areaMFD` ≥
        /// `threadFraction` × D8-Abfluss der Abschnittszelle, und die Flanke
        /// gehört zum eigenen Lauf: außerhalb der Kanalbreite keine Zelle, die
        /// selbst schon so viel über D8 führt), und wie viele
        /// davon die Bankhöhe erreichen; Querschnitte mit mindestens einer
        /// solchen Bank (zählt für den Fadenzahl-Index) von allen.
        var midBarsThreaded = 0, midBarsThreadedMeet = 0
        var sections = 0, sectionsWithBar = 0
        var midBarRelief: [Double] = []
        /// Zum Vergleich: dieselben Bänke aus neu gehobenen UND aufgestockten
        /// Zellen (die Zählung der ersten Fassung).
        var barsInclTopped = 0, midBarsThreadedMeetInclTopped = 0, sectionsWithBarInclTopped = 0
        /// Nur aus AKTIVEN Zellen (Gate offen). `raisedNew` sieht auch
        /// gate-geschlossene Zellen, die `braidPass` in Pass 3 bis
        /// `hf + braidDeltaCeiling` beschüttet (Delta-Schüttung); diese
        /// Zählung trennt sie heraus (Review zu #313).
        var barsActiveOnly = 0, midBarsThreadedMeetActiveOnly = 0, sectionsWithBarActiveOnly = 0

        mutating func add(_ o: Stats) {
            channel += o.channel; active += o.active; lowArea += o.lowArea; pond += o.pond; sea += o.sea
            deposit += o.deposit; depositBarCapped += o.depositBarCapped
            erode += o.erode; erodeScourCapped += o.erodeScourCapped; unchanged += o.unchanged
            noOutlet += o.noOutlet; noOutletDeposit += o.noOutletDeposit
            unchangedBankFull += o.unchangedBankFull; unchangedNoScour += o.unchangedNoScour
            sumDeposit += o.sumDeposit; sumErode += o.sumErode; sumLaterOnDeposit += o.sumLaterOnDeposit
            newAbove += o.newAbove; newAboveAtEnd += o.newAboveAtEnd
            toppedUp += o.toppedUp; toppedUpAtEnd += o.toppedUpAtEnd
            sumRiseNew += o.sumRiseNew; sumRiseTopped += o.sumRiseTopped
            maxAboveNew = max(maxAboveNew, o.maxAboveNew); maxAboveTopped = max(maxAboveTopped, o.maxAboveTopped)
            barWidths += o.barWidths; loadRatio += o.loadRatio; qin += o.qin
            aboveBefore += o.aboveBefore; inactiveDeposit += o.inactiveDeposit
            sumInactiveDeposit += o.sumInactiveDeposit; activeBand += o.activeBand
            midBars += o.midBars; midBarsMeetCriterion += o.midBarsMeetCriterion; midBarRelief += o.midBarRelief
            midBarsThreaded += o.midBarsThreaded; midBarsThreadedMeet += o.midBarsThreadedMeet
            sections += o.sections; sectionsWithBar += o.sectionsWithBar
            barsInclTopped += o.barsInclTopped; midBarsThreadedMeetInclTopped += o.midBarsThreadedMeetInclTopped
            sectionsWithBarInclTopped += o.sectionsWithBarInclTopped
            barsActiveOnly += o.barsActiveOnly; midBarsThreadedMeetActiveOnly += o.midBarsThreadedMeetActiveOnly
            sectionsWithBarActiveOnly += o.sectionsWithBarActiveOnly
        }
    }

    /// Einen Schritt `dt` mit Haken an `braidPass` fahren.
    static func capturedStep(_ t: Terrain, dt: Double) -> Capture? {
        var pre = t.h
        var cap: Capture?
        var aboveByPass: [(String, Int)] = []
        var afterFlow = false
        let cfg = t.cfg, minA = cfg.braidMinCells * cfg.cellSize * cfg.cellSize
        SimProfile.reset()
        SimProfile.enabled = true
        defer { SimProfile.enabled = false; SimProfile.onPassEnd = nil; SimProfile.reset() }
        SimProfile.onPassEnd = { name in
            if name == "computeMFDArea" { afterFlow = true }
            if afterFlow, let name, cap == nil {
                var above = 0
                for k in 0..<cfg.count where t.hf[k] > cfg.sea && t.h[k] > cfg.sea && t.areaMFD[k] >= minA
                    && t.hf[k] - t.h[k] < Terrain.braidShallowDepth && t.h[k] > t.hf[k] { above += 1 }
                aboveByPass.append((name, above))
            }
            if name == "braidPass" {
                cap = Capture(h0: pre, h1: t.h, hf: t.hf, areaMFD: t.areaMFD, qin: t.qs,
                              vegDamp: (0..<t.cfg.count).map { t.vegDamp($0) },
                              aboveByPass: aboveByPass)
            }
            pre = t.h
        }
        t.step(dtYears: dt)
        return cap
    }

    static func stats(_ t: Terrain, _ r: RiverPattern.Reach, _ c: Capture, hEnd: [Double]) -> Stats {
        let n = t.cfg.n, cfg = t.cfg
        let minA = cfg.braidMinCells * cfg.cellSize * cfg.cellSize
        let bar = cfg.braidBarHeight
        // Bankhöhe des Faden-Kriteriums aus #289 (halbe Bankvoll-Tiefe).
        let bankCriterion = RiverPattern.barMinDepths * cfg.meanderBeltDepthPerWidth
            * 2 * r.halfWidthCells * cfg.cellSize
        func active(_ k: Int) -> Bool {
            c.hf[k] > cfg.sea && c.h0[k] > cfg.sea && c.areaMFD[k] >= minA && c.hf[k] - c.h0[k] < Terrain.braidShallowDepth
        }
        func raisedNew(_ k: Int) -> Bool { c.h0[k] <= c.hf[k] && c.h1[k] > c.hf[k] }
        func raisedAny(_ k: Int) -> Bool { c.h1[k] > c.hf[k] && c.h1[k] > c.h0[k] }
        // Seespiegel-Zweig des Passes (Pass 1b: `nbCnt == 0 || wsum <= 0`):
        // kein Nachbar mit tieferem `hf`, oder alle MFD-Gewichte 0.
        func noOutlet(_ k: Int) -> Bool {
            let i = k % n, j = k / n, hfk = c.hf[k]
            var slopes: [Double] = [], sMax = 0.0
            for dj in -1...1 {
                for di in -1...1 where di != 0 || dj != 0 {
                    let ni = i + di, nj = j + dj
                    guard ni >= 0, nj >= 0, ni < n, nj < n else { continue }
                    let d = hfk - c.hf[nj * n + ni]
                    guard d > 0 else { continue }
                    let s = di != 0 && dj != 0 ? d / 2.0.squareRoot() : d
                    guard s > 0 else { continue }
                    slopes.append(s); sMax = max(sMax, s)
                }
            }
            if slopes.isEmpty { return true }
            let p = t.mfdLocalExponent(a: c.areaMFD[k], sMax: sMax, pond: hfk - c.h0[k])
            return slopes.reduce(0) { $0 + pow($1, p) } <= 0
        }
        var s = Stats()
        var seen = Set<Int>()
        for (si, sec) in r.sections.enumerated() {
            // Querschnitt über die ganze Länge, aufeinanderfolgende Doppel
            // (halbe Zellen) zusammengefasst; Kanal = |d| ≤ halbe Breite + 1.
            var cells: [Int] = [], inChannel: [Bool] = []
            for (i, k) in sec.enumerated() {
                let d = -r.sectionReach + 0.5 * Double(i)
                if cells.last == k { inChannel[inChannel.count - 1] = inChannel.last! || abs(d) <= r.halfWidthCells + 1; continue }
                cells.append(k); inChannel.append(abs(d) <= r.halfWidthCells + 1)
            }
            // Breite des aktiven Bands: längster Lauf aktiver Zellen im GANZEN
            // Querschnitt (±`sectionReach`), nicht auf den Kanal beschränkt;
            // ein aktiver Nachbarlauf im Fenster kann ihn stellen. Das Band im
            // Kanal ist damit höchstens so breit.
            var band = 0, bandRun = 0
            for k in cells { if active(k) { bandRun += 1; band = max(band, bandRun) } else { bandRun = 0 } }
            s.activeBand.append(band)
            // Gehobene Läufe (über den Spiegel geschüttet): Breite, Lage, Höhe.
            // Fadenschwelle wie #289: Anteil am D8-Abfluss der Abschnittszelle.
            let qRef = max(RiverPattern.threadFraction * t.area[r.sectionCenters[si]], minA)
            s.sections += 1
            // Läufe gehobener Zellen; `count` = Hauptgröße (neu gehoben).
            func scanBars(_ raised: (Int) -> Bool, count: Bool) -> (bars: Int, threadedMeet: Int) {
                var bars = 0, threadedMeet = 0
                var i = 0
                while i < cells.count {
                    guard raised(cells[i]) else { i += 1; continue }
                    var j = i
                    while j + 1 < cells.count && raised(cells[j + 1]) { j += 1 }
                    if (i...j).contains(where: { inChannel[$0] }) {
                        bars += 1
                        if count { s.barWidths.append(j - i + 1) }
                        if i > 0 && j + 1 < cells.count && active(cells[i - 1]) && active(cells[j + 1]) {
                            let top = (i...j).map { c.h1[cells[$0]] }.max()!
                            let flank = max(c.h1[cells[i - 1]], c.h1[cells[j + 1]])
                            let meets = top - flank >= bankCriterion
                            // Faden wie #289 (`RiverPattern`): Flanke führt ≥ qRef über
                            // MFD und gehört zum eigenen Lauf — außerhalb der Kanalbreite
                            // zählt keine Zelle, die selbst schon qRef über D8 führt
                            // (Zubringer oder Nachbarlauf).
                            func ownThread(_ x: Int) -> Bool {
                                c.areaMFD[cells[x]] >= qRef && (t.area[cells[x]] < qRef || inChannel[x])
                            }
                            let threaded = ownThread(i - 1) && ownThread(j + 1)
                            if count {
                                s.midBars += 1
                                s.midBarRelief.append(top - flank)
                                if meets { s.midBarsMeetCriterion += 1 }
                                if threaded { s.midBarsThreaded += 1 }
                            }
                            if threaded && meets { threadedMeet += 1 }
                        }
                    }
                    i = j + 1
                }
                return (bars, threadedMeet)
            }
            let main = scanBars(raisedNew, count: true)
            s.midBarsThreadedMeet += main.threadedMeet
            if main.threadedMeet > 0 { s.sectionsWithBar += 1 }
            let broad = scanBars(raisedAny, count: false)
            s.barsInclTopped += broad.bars
            s.midBarsThreadedMeetInclTopped += broad.threadedMeet
            if broad.threadedMeet > 0 { s.sectionsWithBarInclTopped += 1 }
            let activeOnly = scanBars({ active($0) && raisedNew($0) }, count: false)
            s.barsActiveOnly += activeOnly.bars
            s.midBarsThreadedMeetActiveOnly += activeOnly.threadedMeet
            if activeOnly.threadedMeet > 0 { s.sectionsWithBarActiveOnly += 1 }
            // Scour-Deckel wie im Pass: halber Weg zum tiefsten Empfänger
            // (Nachbarn mit tieferem `hf`, ihr `h` von vor dem Pass).
            func scourCap(_ k: Int) -> Double {
                let i = k % n, j = k / n, hk = c.h0[k], hfk = c.hf[k]
                var lowest = hk
                for dj in -1...1 {
                    for di in -1...1 where di != 0 || dj != 0 {
                        let ni = i + di, nj = j + dj
                        guard ni >= 0, nj >= 0, ni < n, nj < n else { continue }
                        let nb = nj * n + ni
                        if c.hf[nb] < hfk { lowest = min(lowest, c.h0[nb]) }
                    }
                }
                return max(0, hk - lowest) * Terrain.braidScourFraction
            }
            for (idx, k) in cells.enumerated() where inChannel[idx] {
                guard seen.insert(k).inserted else { continue }
                s.channel += 1
                let hk = c.h0[k], hfk = c.hf[k]
                let dh = c.h1[k] - hk
                if hfk <= cfg.sea || hk <= cfg.sea { s.sea += 1; continue }
                if !active(k) {
                    if c.areaMFD[k] < minA { s.lowArea += 1 } else { s.pond += 1 }
                    if dh > 0 { s.inactiveDeposit += 1; s.sumInactiveDeposit += dh }
                    continue
                }
                s.active += 1
                s.qin.append(c.qin[k])
                if hk > hfk { s.aboveBefore += 1 }
                if noOutlet(k) {
                    // Seespiegel-Zweig: Ablagerung höchstens bis `hf`, kein
                    // Deckel, keine Kapazität.
                    s.noOutlet += 1
                    if dh > 0 {
                        s.noOutletDeposit += 1
                        s.sumDeposit += dh
                        s.sumLaterOnDeposit += hEnd[k] - c.h1[k]
                    }
                    continue
                }
                if dh > 0 {
                    s.deposit += 1
                    s.sumDeposit += dh
                    s.sumLaterOnDeposit += hEnd[k] - c.h1[k]
                    if hk <= hfk && c.h1[k] > hfk {
                        s.newAbove += 1
                        s.sumRiseNew += c.h1[k] - hfk
                        s.maxAboveNew = max(s.maxAboveNew, c.h1[k] - hfk)
                        if hEnd[k] > hfk { s.newAboveAtEnd += 1 }
                    } else if hk > hfk {
                        s.toppedUp += 1
                        s.sumRiseTopped += dh
                        s.maxAboveTopped = max(s.maxAboveTopped, c.h1[k] - hfk)
                        if hEnd[k] > hfk { s.toppedUpAtEnd += 1 }
                    }
                    if c.h1[k] >= hfk + bar - 1e-12 {
                        s.depositBarCapped += 1
                    } else if c.qin[k] > 0 {
                        s.loadRatio.append(c.qin[k] / (c.qin[k] - dh))
                    }
                } else if dh < 0 {
                    s.erode += 1
                    s.sumErode += dh
                    let maxScour = scourCap(k)
                    // Relativ UND absolut wie die Bank-Seite: `dh` trägt einen
                    // absoluten Rundungsfehler von ~ulp(h)/2, der bei winzigem
                    // `maxScour` die relative Toleranz übersteigt.
                    if -dh >= maxScour * (1 - 1e-9) - 1e-12 {
                        s.erodeScourCapped += 1
                    } else if c.vegDamp[k] > 0 {
                        let cap = c.qin[k] + (-dh) / c.vegDamp[k]
                        s.loadRatio.append(c.qin[k] / cap)
                    }
                } else {
                    s.unchanged += 1
                    if hk >= hfk + bar - 1e-12 { s.unchangedBankFull += 1 }
                    if scourCap(k) == 0 { s.unchangedNoScour += 1 }
                }
            }
        }
        return s
    }

    static func pct(_ a: Int, _ b: Int) -> Double { b > 0 ? 100 * Double(a) / Double(b) : .nan }

    static func quantile(_ v: [Double], _ q: Double) -> Double {
        let f = v.sorted()
        return f.isEmpty ? .nan : f[min(f.count - 1, Int(q * Double(f.count)))]
    }
}

/// Messreihe Issue #304, Schritt 1 (Produktions-Config, gealterte Welt):
///
///     RS_MEASURE=1 swift test -c release --package-path SimCore \
///         --filter testBraidReachDiagnostic
///
/// Welten und Abschnitte wie `testRiverPatternDiagnostic` (Seeds 1337/42/20,
/// 20k/50k/100k Jahre, Schritte zu 1000 Jahren); gemessen wird der LETZTE
/// Schritt vor jedem Messjahr. `RS_SEED` und `RS_YEARS` wie dort,
/// `RS_BRAID_DT` setzt die Länge des gemessenen Schritts (Standard 1000;
/// der Scour-Deckel gilt je Schritt, s. AGENTS.md § benannte Reste). Der
/// Vorlauf fährt Schritte zu höchstens 1000 Jahren bis `Messjahr − dt`; mit
/// einem anderen `dt` verschiebt sich damit das ganze Schrittraster, die Welt
/// ist eine andere als im Standardlauf.
final class BraidReachMeasurements: XCTestCase {
    func testBraidReachDiagnostic() throws {
        try skipUnlessMeasuring()
        let env = ProcessInfo.processInfo.environment
        let onlySeed = env["RS_SEED"].flatMap { UInt32($0) }
        let maxYear = env["RS_YEARS"].flatMap { Double($0) } ?? 100_000
        let dtM = env["RS_BRAID_DT"].flatMap { Double($0) } ?? 1000
        // Über 0 und höchstens bis zum ersten Messjahr (20.000): sonst wäre
        // die Rate je 1000 J. unendlich, `step` liefe rückwärts, oder der
        // gemessene Schritt endete hinter dem Messjahr.
        guard dtM > 0, dtM <= 20_000 else {
            XCTFail("RS_BRAID_DT = \(dtM) liegt außerhalb von (0, 20000]")
            return
        }
        typealias B = BraidReach
        let m = RiverPattern.metersPerHeightUnit
        let per1000 = 1000 / dtM
        print(String(format: "\n=== BRAIDPASS #304: gemessener Schritt %.0f J., braidBarHeight %.0f m, braidMinCells %.0f ===",
                     dtM, SimConfig.production.braidBarHeight * m, SimConfig.production.braidMinCells))
        var lines: [String] = [], aboveLines: [String] = []
        var pooled: [(RiverPattern.Reach, B.Stats)] = []
        for seed in RiverPatternMeasurements.seeds where onlySeed == nil || onlySeed == seed {
            let t = Terrain(config: .production, seed: seed, settleYears: SimConfig.productionSettleYears)
            var year = 0.0
            for target in RiverPatternMeasurements.years where target <= maxYear + 1e-6 {
                let measureFrom = target - dtM
                while year < measureFrom - 1e-6 {
                    let dt = min(1000, measureFrom - year)
                    t.step(dtYears: dt)
                    year += dt
                }
                guard let cap = B.capturedStep(t, dt: dtM) else {
                    XCTFail("braidPass lief im gemessenen Schritt nicht"); return
                }
                year += dtM
                let survey = RiverPattern.survey(t)
                var tot = B.Stats()
                for r in survey.reaches {
                    let st = B.stats(t, r, cap, hEnd: t.h)
                    tot.add(st)
                    pooled.append((r, st))
                }
                let line = String(
                    format: "| %d | %.0f | %d | %.0f %% | %.1f %% | %.0f %% | %.0f %% | %.1f %% | %.0f %% | %.1f %% | %.0f %% | %.1f %% | %+.3f | %+.3f |",
                    seed, year, survey.reaches.count,
                    B.pct(tot.active, tot.channel), B.pct(tot.noOutlet, tot.active),
                    B.pct(tot.deposit, tot.active), B.pct(tot.erode, tot.active),
                    B.pct(tot.depositBarCapped, tot.deposit), B.pct(tot.erodeScourCapped, tot.erode),
                    B.pct(tot.newAbove, tot.active), B.pct(tot.newAboveAtEnd, tot.newAbove),
                    B.pct(tot.toppedUp, tot.active),
                    tot.sumDeposit * m * per1000 / Double(max(1, tot.active)),
                    tot.sumErode * m * per1000 / Double(max(1, tot.active)))
                lines.append(line); print(line)
                // Wer hebt Gate-Zellen vor dem Pass über den Spiegel? Der erste
                // Eintrag (nach dem Abflussfeld) ist der Ausgangsstand, danach
                // nur Pässe, die die Zahl ändern, als Netto-Differenz.
                var moves: [String] = []
                if let first = cap.aboveByPass.first {
                    moves.append(String(format: "Start (%@) %d", first.0, first.1))
                    var prev = first.1
                    for (pass, cells) in cap.aboveByPass.dropFirst() {
                        if cells != prev { moves.append(String(format: "%@ %+d", pass, cells - prev)) }
                        prev = cells
                    }
                }
                let ab = String(format: "ÜBER SPIEGEL %d %.0f (Gate-Zellen, ganze Insel): ", seed, year)
                    + moves.joined(separator: ", ")
                aboveLines.append(ab); print(ab); flushStdout()
            }
        }
        print("\n=== BRAIDPASS #304: je Welt (Kanalzellen aller Abschnitte) ===")
        print("| Seed | Jahr | Abschnitte | aktiv | kein Empfänger | Ablagerung | Abtrag | Bank-Deckel | Scour-Deckel | neu über Spiegel | davon am Schrittende | aufgestockt | Ablagerung m/1000 J. | Abtrag m/1000 J. |")
        print("| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        lines.forEach { print($0) }

        print("\n=== BRAIDPASS #304: Gate-Zellen über dem Spiegel vor dem Pass, NETTO-Änderung je Pass ===")
        aboveLines.forEach { print($0) }
        print("\n=== BRAIDPASS #304: Gate und Bilanz je Gefälle-Klasse (alle Welten, \(pooled.count) Abschnitte) ===")
        print("| Gefälle | Abschnitte | ω_v Median (W/m²) | Kanalbreite (Zellen) | Kanalzellen | aktiv | areaMFD zu klein | Becken | Meer | kein Empfänger (davon mit Abl.) | Ablagerung | Abtrag | unverändert | davon im Zustand Bank voll (nicht disjunkt) | davon im Zustand Scour-Deckel 0 (nicht disjunkt) | Bank-Deckel (von Abl.) | Scour-Deckel (von Abtrag) |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        var bins: [(String, [RiverPattern.Reach], B.Stats)] = []
        for b in B.slopeBins {
            let sel = pooled.filter { $0.0.slope >= b.lo && $0.0.slope < b.hi }
            var s = B.Stats()
            sel.forEach { s.add($0.1) }
            bins.append((b.label, sel.map(\.0), s))
        }
        var all = B.Stats()
        pooled.forEach { all.add($0.1) }
        bins.append(("alle", pooled.map(\.0), all))
        // Gegenprobe Gürtel: Abschnitte, die ein Gürtel-Lauf zur Hälfte deckt
        // (#289 `beltCover`), gegen den Rest.
        for (label, belt) in [("Gürtel ≥ 50 %", true), ("Gürtel < 50 %", false)] {
            let sel = pooled.filter { ($0.0.beltCover >= 0.5) == belt }
            var s = B.Stats()
            sel.forEach { s.add($0.1) }
            bins.append((label, sel.map(\.0), s))
        }
        for (label, rs, s) in bins {
            print(String(format: "| %@ | %d | %.0f | %.1f | %d | %.0f %% | %.0f %% | %.0f %% | %.0f %% | %.1f %% (%.0f %%) | %.0f %% | %.0f %% | %.0f %% | %.0f %% | %.0f %% | %.1f %% | %.0f %% |",
                         label, rs.count, RiverPattern.median(rs.map(\.omega)),
                         RiverPattern.median(rs.map { 2 * $0.halfWidthCells }), s.channel,
                         B.pct(s.active, s.channel), B.pct(s.lowArea, s.channel), B.pct(s.pond, s.channel), B.pct(s.sea, s.channel),
                         B.pct(s.noOutlet, s.active), B.pct(s.noOutletDeposit, s.noOutlet),
                         B.pct(s.deposit, s.active), B.pct(s.erode, s.active), B.pct(s.unchanged, s.active),
                         B.pct(s.unchangedBankFull, s.unchanged), B.pct(s.unchangedNoScour, s.unchanged),
                         B.pct(s.depositBarCapped, s.deposit), B.pct(s.erodeScourCapped, s.erode)))
        }
        print("\n=== BRAIDPASS #304: Bank-Aufbau je Gefälle-Klasse (aktive Kanalzellen, m je 1000 J.) ===")
        print("| Gefälle | Ablagerung Ø | Abtrag Ø | netto Ø | neu über Spiegel Ø / aufgestockt Ø | Rest des Schritts auf Ablagerungszellen (Anteil der Ablagerung) | neu über Spiegel gehoben | davon am Schrittende | aufgestockt | davon am Schrittende | höchste Bank über Spiegel neu / aufgestockt (m) | Bankbreite Median / P90 / max (Zellen) | Fracht/Kapazität Median (ohne Deckel, n) | Fracht Median (m) |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        for (label, _, s) in bins {
            let a = Double(max(1, s.active))
            let w = s.barWidths.map(Double.init)
            print(String(format: "| %@ | %+.3f | %+.3f | %+.3f | %+.4f / %+.4f | %@ | %.2f %% (%d) | %.0f %% | %.2f %% (%d) | %.0f %% | %.2f / %.2f | %@ | %.2f (%d) | %.3f |",
                         label, s.sumDeposit * m * per1000 / a, s.sumErode * m * per1000 / a,
                         (s.sumDeposit + s.sumErode) * m * per1000 / a,
                         s.sumRiseNew * m * per1000 / a, s.sumRiseTopped * m * per1000 / a,
                         s.sumDeposit > 0 ? String(format: "%+.2f", s.sumLaterOnDeposit / s.sumDeposit) : "–",
                         B.pct(s.newAbove, s.active), s.newAbove, B.pct(s.newAboveAtEnd, s.newAbove),
                         B.pct(s.toppedUp, s.active), s.toppedUp, B.pct(s.toppedUpAtEnd, s.toppedUp),
                         s.maxAboveNew * m, s.maxAboveTopped * m,
                         w.isEmpty ? "–" : String(format: "%.0f / %.0f / %.0f", B.quantile(w, 0.5), B.quantile(w, 0.9), w.max()!),
                         B.quantile(s.loadRatio, 0.5), s.loadRatio.count, B.quantile(s.qin, 0.5) * m))
        }
        print("\n=== BRAIDPASS #304: Lage der Bänke je Gefälle-Klasse ===")
        print("| Gefälle | aktives Band Median / P90 (Zellen) | neu gehobene Läufe | davon Mittelbank | Mittelbank-Höhe über Flanke Median / P90 (m) | Mittelbänke ≥ Bank-Kriterium #289 | Mittelbänke zwischen Fäden #289 (davon ≥ Kriterium) | Querschnitte mit solcher Bank | mit aufgestockten: Läufe / Bänke zwischen Fäden ≥ Kriterium / Querschnitte | nur aktive Zellen: Läufe / Bänke zwischen Fäden ≥ Kriterium / Querschnitte | aktiv schon vor dem Pass über Spiegel | inaktive Kanalzellen mit Ablagerung (m/1000 J. je Kanalzelle) |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        for (label, _, s) in bins {
            let band = s.activeBand.map(Double.init)
            print(String(format: "| %@ | %.0f / %.0f | %d | %d (%.0f %%) | %.2f / %.2f | %d | %d (%d) | %d / %d (%.1f %%) | %d / %d / %d (%.1f %%) | %d / %d / %d (%.1f %%) | %.1f %% | %d (%+.3f) |",
                         label, B.quantile(band, 0.5), B.quantile(band, 0.9), s.barWidths.count,
                         s.midBars, B.pct(s.midBars, s.barWidths.count),
                         B.quantile(s.midBarRelief, 0.5) * m, B.quantile(s.midBarRelief, 0.9) * m,
                         s.midBarsMeetCriterion, s.midBarsThreaded, s.midBarsThreadedMeet,
                         s.sectionsWithBar, s.sections, B.pct(s.sectionsWithBar, s.sections),
                         s.barsInclTopped, s.midBarsThreadedMeetInclTopped, s.sectionsWithBarInclTopped,
                         B.pct(s.sectionsWithBarInclTopped, s.sections),
                         s.barsActiveOnly, s.midBarsThreadedMeetActiveOnly, s.sectionsWithBarActiveOnly,
                         B.pct(s.sectionsWithBarActiveOnly, s.sections),
                         B.pct(s.aboveBefore, s.active), s.inactiveDeposit,
                         s.sumInactiveDeposit * m * per1000 / Double(max(1, s.channel))))
        }
        print("=== ENDE BRAIDPASS ===\n")
    }
}
