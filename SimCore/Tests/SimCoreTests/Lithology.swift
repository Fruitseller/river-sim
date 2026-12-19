import XCTest
@testable import SimCore

/// Wächter + Messreihe zum **Gesteinsfeld** (Issue #12): räumlich variable
/// Erodierbarkeit und Hangdiffusivität aus einem deterministischen, seed-
/// abhängigen Lithologie-Feld (`Terrain.buildLithologyField` /
/// `Terrain.updateLithology`, Kalibrier-Logbuch bei `SimConfig.lithologyEnabled`).
///
/// Die Abnahmekriterien des Tickets und ihre Wächter hier:
/// 1. deterministisch je Seed → `testFieldIsDeterministicPerSeed`
/// 2. Erodierbarkeit UND Diffusivität lesen daraus → `testBothRatesReadTheField`
/// 3. Härtekontrast hält einen Hangknick ≥ 20k Jahre →
///    `testHardnessContrastHoldsSlopeBreak` (+ `testDiffusionContrastEffectIsMeasured`)
/// 4. kein Einebnen/Runaway, auch im weichsten Gestein →
///    `testSoftestRockDoesNotFlatten`
final class Lithology: XCTestCase {

    /// Produktionsphysik in Testauflösung (die reinen Performance-Schalter der
    /// Produktion sind verhaltensneutral, s. AGENTS.md).
    private func cfg(n: Int = 192) -> SimConfig {
        var c = SimConfig(); c.n = n; c.world = calibrationWorld
        c.rangeLandform = calibrationRangeLandform  // Großform vor #174
        c.meanderBelt = calibrationMeanderBelt  // Mäander-Mechanik vor #174
        c.iceFirnTemp = calibrationIceFirnTemp  // Firn-Grenze 0.5731: die Gegenprobe braucht Eis
        c.deltaTrapFraction = calibrationDeltaTrapFraction  // ohne Delta-Schüttung, s. dort

        c.pinIceBeforeAvalanche()  // ohne Abgang: s. TestCalibration
        return c
    }

    /// REFERENZARM: das Feld wird gerechnet, wirkt aber auf keine Rate. Damit
    /// partitionieren beide Arme dieselben Zellen nach derselben Härte — der
    /// Unterschied kann nur aus der Wirkung kommen, nicht aus der Auswahl.
    private func uniformCfg(n: Int = 192) -> SimConfig {
        var c = cfg(n: n)
        c.lithContrast = 0
        c.lithDiffusionContrast = 0
        return c
    }

    // MARK: - Kennzahlen

    /// Makro-Steigung (±2 Zellen, wie Regen/Vegetation/Biom-Farbe sie lesen —
    /// die Per-Zell-Steigung wäre nach der Pre-Erosion überall „steil").
    /// Rechnet NICHT selbst, sondern ruft die Produktions-Quelle
    /// `Terrain.macroSlope`; hier steht nur die Rand-Bewachung dazu (die Formel
    /// gilt erst ab 2 Zellen Abstand vom Rand).
    private func macroSlope(_ t: Terrain, _ k: Int) -> Double {
        let n = t.cfg.n
        let i = k % n, j = k / n
        guard i > 1, i < n - 2, j > 1, j < n - 2 else { return 0 }
        return Terrain.macroSlope(t.h, k, n)
    }

    /// **Hangknick-Signal**: mittlere Makro-Steigung auf HARTEN gegen WEICHE
    /// Zellen — die geomorphologische Signatur eines lithologischen Knickpunkts
    /// (im Fließgleichgewicht S ∝ (U/K)^(1/n): hartes Gestein trägt die steile
    /// Stufe, weiches die flache Rampe). 1.0 = kein Zusammenhang.
    ///
    /// **Lokal gepaart** (Fenster von `window`² Zellen, Verhältnis je Fenster,
    /// gepoolt mit min(hart, weich) als Gewicht). Die Paarung ist nicht Kosmetik,
    /// sondern der Kern der Kennzahl: global gemittelt ist sie konfundiert und
    /// zeigt auch im REFERENZARM ein Signal (gemessen n=192, Seed 1337, 20k J.:
    /// 1.16 statt 1.00; die mittlere Abtragstiefe der „harten" gegen die
    /// „weichen" Zellen liegt dort sogar bei 5.4). Ursache ist die
    /// Provinz-Komponente: sie klumpt die Härteklassen räumlich, und die
    /// Erosionsrate der Insel schwankt zwischen Küste, Luv und Lee um mehr als
    /// den Härtekontrast. Innerhalb eines 16×16-Fensters sind Lage, Klima und
    /// Höhenband praktisch konstant, und über hart/weich entscheidet die Lage der
    /// Schichtebene (Fallen + Faltung) — genau der Kontakt, an dem ein
    /// lithologischer Hangknick sitzt.
    ///
    /// Gepoolt wird als GEOMETRISCHES Mittel der Fenster-Verhältnisse (Mittel der
    /// Logarithmen): das arithmetische Mittel von Quotienten ist nach oben
    /// verzerrt, wenn der Nenner klein werden kann (Fenster, in denen eine flache
    /// Ebene komplett in die weiche Klasse fällt) — gemessen hob das den
    /// Referenzarm allein durch diese Verzerrung auf 1.12. Das Log-Mittel ist
    /// symmetrisch: hart/weich getauscht liefert exakt den Kehrwert, reines
    /// Rauschen also 1.0.
    ///
    /// Gezählt wird nur trockenes Land (Seeböden haben per Konstruktion Steigung
    /// ≈ 0) und nur der Härte-Kern (|hard| > 0.33), damit die Kontaktzonen
    /// dazwischen das Signal nicht verwässern.
    private func slopeBreakSignal(_ t: Terrain,
                                  window: Int = 16) -> (signal: Double, hardCells: Int, softCells: Int) {
        guard t.lithHardness.count == t.cfg.count else { return (1, 0, 0) }
        let n = t.cfg.n
        var nHard = 0, nSoft = 0
        var wsum = 0.0, acc = 0.0
        var j0 = 0
        while j0 < n {
            var i0 = 0
            while i0 < n {
                var sh = 0.0, ss = 0.0, ch = 0, cs = 0
                for j in j0..<min(n, j0 + window) {
                    for i in i0..<min(n, i0 + window) {
                        let k = j * n + i
                        guard t.h[k] > t.cfg.sea, t.hf[k] - t.h[k] < 0.01 else { continue }
                        let hard = t.lithHardness[k]
                        guard abs(hard) > 0.33 else { continue }
                        if hard > 0 { sh += macroSlope(t, k); ch += 1 }
                        else { ss += macroSlope(t, k); cs += 1 }
                    }
                }
                nHard += ch; nSoft += cs
                if ch >= 20 && cs >= 20 {
                    let mh = sh / Double(ch), ms = ss / Double(cs)
                    if mh > 1e-9 && ms > 1e-9 {
                        let w = Double(min(ch, cs))
                        acc += w * log(mh / ms); wsum += w
                    }
                }
                i0 += window
            }
            j0 += window
        }
        guard wsum > 0 else { return (1, nHard, nSoft) }
        return (exp(acc / wsum), nHard, nSoft)
    }

    /// Zweite, unabhängige Lesart derselben Physik: mittlere ABTRAGSTIEFE
    /// (h₀ − h) auf Zellen, die bei t₀ hart bzw. weich waren. < 1 heißt: das
    /// harte Gestein wurde weniger abgetragen. Diagnose-Kennzahl für die
    /// Messreihe (der Wächter hängt am Hangknick-Signal).
    private func lowering(_ t: Terrain, h0: [Double], hard0: [Double]) -> Double {
        var dHard = 0.0, dSoft = 0.0
        var nHard = 0, nSoft = 0
        for k in 0..<t.cfg.count where h0[k] > t.cfg.sea {
            let d = h0[k] - t.h[k]
            if hard0[k] > 0.33 { dHard += d; nHard += 1 }
            else if hard0[k] < -0.33 { dSoft += d; nSoft += 1 }
        }
        guard nHard > 100, nSoft > 100, dSoft > 0 else { return 1 }
        return (dHard / Double(nHard)) / (dSoft / Double(nSoft))
    }

    private func fractionInBasins(_ t: Terrain) -> Double {
        var wet = 0, land = 0
        for k in 0..<t.cfg.count where t.hf[k] > t.cfg.sea {
            land += 1
            if t.hf[k] - t.h[k] > 0.01 { wet += 1 }
        }
        return land == 0 ? 0 : Double(wet) / Double(land)
    }

    private func run(_ t: Terrain, to years: Double, dt: Double = 500) {
        while t.years < years { t.step(dtYears: dt) }
    }

    // MARK: - Abnahme 1: Determinismus

    /// Gleicher Seed → gleiches Feld, anderer Seed → anderes Feld. Und: der
    /// gesamte Zeitschritt bleibt mit dem Feld bit-identisch reproduzierbar (die
    /// Ableitung läuft datenparallel über disjunkte Indexbereiche, s. AGENTS.md
    /// „Determinismus ist eine getestete Invariante").
    func testFieldIsDeterministicPerSeed() {
        let c = cfg(n: 128)
        let a = Terrain(config: c, seed: 1337)
        let b = Terrain(config: c, seed: 1337)
        let other = Terrain(config: c, seed: 7)

        XCTAssertEqual(a.lithHardness.count, c.count, "Gesteinsfeld fehlt")
        XCTAssertEqual(a.lithHardness, b.lithHardness, "gleicher Seed → unterschiedliches Feld")
        XCTAssertEqual(a.lithErodeK, b.lithErodeK, "Erodierbarkeit nicht reproduzierbar")
        XCTAssertNotEqual(a.lithHardness, other.lithHardness, "Feld hängt nicht am Seed")

        // Das Feld nutzt seine Spanne wirklich aus (sonst wäre alles ein
        // Einheitsgestein mit ±ε und die Wirkung wäre nicht messbar).
        let hi = a.lithHardness.max()!, lo = a.lithHardness.min()!
        XCTAssertGreaterThan(hi, 0.6, "kein hartes Gestein im Feld")
        XCTAssertLessThan(lo, -0.6, "kein weiches Gestein im Feld")
        // Mittelwert nahe 0 → K hat Mittel ≈ 1, die globale Rate bleibt kalibriert.
        let mean = a.lithHardness.reduce(0, +) / Double(c.count)
        XCTAssertLessThan(abs(mean), 0.15, "Härte im Mittel verschoben (\(mean)) — globale Rate driftet")

        run(a, to: 3000); run(b, to: 3000)
        XCTAssertEqual(a.h, b.h, "Lauf mit Gesteinsfeld nicht bit-identisch reproduzierbar")
        XCTAssertEqual(a.lithHardness, b.lithHardness, "Feld-Fortschreibung nicht deterministisch")
    }

    /// `lithContrast = 0` (Feld gerechnet, wirkungslos) muss BIT-IDENTISCH zum
    /// abgeschalteten Feature sein. Das ist die Grundlage aller A/B-Messungen:
    /// der Referenzarm darf sich nur durch die WIRKUNG unterscheiden, nicht durch
    /// eine veränderte Arithmetik (dieselbe Doktrin wie
    /// `RainWeightedFlow.testUniformRainWeightIsBitIdentical`).
    func testZeroContrastIsBitIdenticalToDisabled() {
        var off = cfg(n: 128); off.lithologyEnabled = false
        let a = Terrain(config: off, seed: 1337)
        let b = Terrain(config: uniformCfg(n: 128), seed: 1337)
        XCTAssertEqual(a.h, b.h, "Nullkontrast weicht schon bei der Generierung ab")
        run(a, to: 3000); run(b, to: 3000)
        XCTAssertEqual(a.h, b.h, "Nullkontrast ist nicht bit-identisch zum Aus-Zustand")
        XCTAssertEqual(a.rock, b.rock, "Fels/Sediment-Bilanz weicht ab")
    }

    // MARK: - Abnahme 2: beide Raten lesen das Feld

    /// Getrennter Nachweis für BEIDE Kopplungen: nur `lithContrast` verändert
    /// (Diffusion neutral) muss die Landschaft verschieben, und nur
    /// `lithDiffusionContrast` verändert (Erodierbarkeit neutral) ebenfalls.
    /// Damit hängt kein Kriterium an der Summe der beiden Wege.
    func testBothRatesReadTheField() {
        let base = uniformCfg(n: 128)

        var erodeOnly = base; erodeOnly.lithContrast = 0.6
        let ref1 = Terrain(config: base, seed: 1337)
        let ero = Terrain(config: erodeOnly, seed: 1337)
        run(ref1, to: 2000); run(ero, to: 2000)
        XCTAssertNotEqual(ref1.h, ero.h, "Erodierbarkeit liest das Gesteinsfeld nicht")

        var diffOnly = base; diffOnly.lithDiffusionContrast = 0.45
        let ref2 = Terrain(config: base, seed: 1337)
        let dif = Terrain(config: diffOnly, seed: 1337)
        run(ref2, to: 2000); run(dif, to: 2000)
        XCTAssertNotEqual(ref2.h, dif.h, "Hangdiffusivität liest das Gesteinsfeld nicht")
    }

    // MARK: - Abnahme 3: der Hangknick hält 20.000 Jahre

    /// Ein Härtekontrast baut einen Hangknick auf und HÄLT ihn über 20.000 Jahre,
    /// statt wegerodiert oder wegdiffundiert zu werden: die harten Bänke tragen
    /// messbar steilere Hänge als die weichen (Kennzahl `slopeBreakSignal`).
    ///
    /// Gegen den Referenzarm (Feld gerechnet, wirkungslos) gemessen — dort
    /// partitioniert dieselbe Härte dieselben Zellen und das Verhältnis bleibt
    /// bei 1: das Signal kommt also aus der WIRKUNG des Gesteins, nicht aus einer
    /// Korrelation zwischen Härtefeld und Topografie.
    ///
    /// **Schmelzwasser (Issue #36) und Gletscher (Issue #35) ausgepinnt**, in
    /// BEIDEN Armen. Grund ist die Kennzahl, nicht die Mechanik: die Härte enthält
    /// die stratigraphische Schichtwelle und hängt damit per Konstruktion an `h` —
    /// jeder Prozess, der gezielt das HOCHLAND steiler macht, hebt deshalb auch
    /// den Referenzarm, in dem die Härte gar nicht wirkt. Genau das tun beide: die
    /// Schmelze sitzt im Ablationssaum, das Eis noch höher. Gemessen (n=192,
    /// Seed 1337, 20k J., `docs/glacier-measurements.md` §J):
    ///
    /// | | Eis aus | Eis an |
    /// |---|---|---|
    /// | Schmelze aus | an 1.1781 / aus 1.0282 | an 1.1423 / aus 1.0843 |
    /// | Schmelze an | an 1.1950 / aus 1.0995 | an 1.1853 / aus 1.0710 |
    ///
    /// Was jeder der beiden Prozesse anhebt, ist der REFERENZARM (1.0282 → 1.0843
    /// bzw. → 1.0995); die inhaltlichen Zusicherungen (Signal > 1.10, Abstand zum
    /// Referenzarm > 0.06) halten in allen vier Feldern, die REINHEITS-Schranke
    /// des Referenzarms (|aus − 1| < 0.08) nur im eis- UND schmelzfreien. Der
    /// Wächter läuft deshalb dort (dieselbe Doktrin wie die Pins in
    /// `EndorheicEvaporation`), und dass die Mechanik die volle
    /// Produktionsphysik übersteht, prüft `testSlopeBreakSurvivesMeltRunoff`
    /// daneben — der Arm mit Schmelze UND Eis.
    func testHardnessContrastHoldsSlopeBreak() {
        var onCfg = cfg(); onCfg.meltRunoffEnabled = false; onCfg.iceEnabled = false
        var offCfg = uniformCfg(); offCfg.meltRunoffEnabled = false; offCfg.iceEnabled = false
        let on = Terrain(config: onCfg, seed: 1337)
        let off = Terrain(config: offCfg, seed: 1337)
        let s0On = slopeBreakSignal(on).signal
        let s0Off = slopeBreakSignal(off).signal
        let h0On = on.h, hard0On = on.lithHardness
        let h0Off = off.h, hard0Off = off.lithHardness

        run(on, to: 20_000); run(off, to: 20_000)
        let sOn = slopeBreakSignal(on)
        let sOff = slopeBreakSignal(off)
        print("[#12] Hangknick-Signal n=\(on.cfg.n) Seed 1337 — an: J0 \(s0On) → J20k \(sOn.signal) "
              + "(hart \(sOn.hardCells) / weich \(sOn.softCells) Zellen); "
              + "aus: J0 \(s0Off) → J20k \(sOff.signal)")
        print("[#12] Abtragstiefe hart/weich über 20k — an: \(lowering(on, h0: h0On, hard0: hard0On)), "
              + "aus: \(lowering(off, h0: h0Off, hard0: hard0Off))")

        XCTAssertGreaterThan(sOn.signal, 1.10,
            "kein Hangknick nach 20k Jahren (Signal \(sOn.signal)) — Härtekontrast wirkungslos")
        XCTAssertGreaterThan(sOn.signal, sOff.signal + 0.06,
            "Signal steckt im Referenzarm (an \(sOn.signal) gegen aus \(sOff.signal))")
        XCTAssertLessThan(abs(sOff.signal - 1), 0.08,
            "Referenzarm zeigt selbst ein Signal (\(sOff.signal)) — die Kennzahl misst nicht die Wirkung")
    }

    /// Gegenprobe zu BEIDEN Pins im Wächter darüber: unter voller
    /// Produktionsphysik — `cfg()` ist unverändert, also mit **Schmelzwasser**
    /// (Issue #36) UND **Gletschern** (Issue #35) — hält der Hangknick genauso
    /// (gemessen an 1.1853 gegen aus 1.0710, 406 vergletscherte Zellen).
    /// Geprüft werden die beiden inhaltlichen Zusicherungen; die Reinheit des
    /// Referenzarms ist hier bewusst KEINE Zusicherung — sie ist eine Eigenschaft
    /// der Kennzahl auf einer schnee- und eisfreien Bahn, s. die Begründung oben.
    ///
    /// Die Testaufbau-Prüfungen halten fest, dass dieser Arm die ausgepinnten
    /// Prozesse wirklich fährt: sonst würde die Gegenprobe still leer laufen,
    /// wenn ein Default kippt oder die Bahn ihr Eis verliert.
    func testSlopeBreakSurvivesMeltRunoff() {
        let on = Terrain(config: cfg(), seed: 1337)
        let off = Terrain(config: uniformCfg(), seed: 1337)
        XCTAssertTrue(on.cfg.meltRunoffEnabled, "Testaufbau: Schmelzwasser ist aus")
        XCTAssertTrue(on.cfg.iceEnabled, "Testaufbau: der Gletscher-Pass ist aus")
        run(on, to: 20_000); run(off, to: 20_000)
        let sOn = slopeBreakSignal(on).signal, sOff = slopeBreakSignal(off).signal
        let glaciated = on.underIce.isEmpty ? 0 : on.underIce.filter { $0 }.count
        print("[#12] Hangknick-Signal MIT Schmelze (#36) UND Eis (#35) — an: \(sOn), "
              + "aus: \(sOff), vergletscherte Zellen: \(glaciated)")
        XCTAssertGreaterThan(glaciated, 100,
            "Testaufbau: nur \(glaciated) vergletscherte Zellen — die Gegenprobe prüft kein Eis")
        XCTAssertGreaterThan(sOn, 1.10,
            "kein Hangknick unter Produktionsphysik (Signal \(sOn))")
        XCTAssertGreaterThan(sOn, sOff + 0.06,
            "Signal steckt im Referenzarm (an \(sOn) gegen aus \(sOff))")
    }

    /// Was der DIFFUSIONS-Kontrast zum Hangknick beiträgt — gemessen, nicht
    /// behauptet: **nichts Messbares.** Der Knick kommt aus der fluvialen Rate;
    /// mit `lithDiffusionContrast = 0` ist das Signal bei 20k praktisch gleich
    /// (Zahlen im Log, s. docs/lithology-measurements.md §C). Die Kopplung bleibt
    /// trotzdem drin — sie ist Abnahmekriterium 2 des Tickets und physikalisch
    /// Standard (härteres Gestein liefert weniger Regolith, kriecht also weniger);
    /// dieser Wächter hält nur fest, dass der Knick NICHT an ihr hängt, damit
    /// niemand die Behauptung nachträglich in die Doku schreibt.
    func testDiffusionContrastEffectIsMeasured() {
        var noDiff = cfg(); noDiff.lithDiffusionContrast = 0
        let full = Terrain(config: cfg(), seed: 1337)
        let flat = Terrain(config: noDiff, seed: 1337)
        run(full, to: 20_000); run(flat, to: 20_000)
        let sFull = slopeBreakSignal(full).signal, sFlat = slopeBreakSignal(flat).signal
        print("[#12] Hangknick-Signal 20k — lithDiffusionContrast 0.45: \(sFull), 0: \(sFlat)")
        XCTAssertNotEqual(full.h, flat.h, "Diffusions-Kopplung ist wirkungslos verdrahtet")
        XCTAssertGreaterThan(sFull, 1.10, "Hangknick fehlt mit Diffusions-Kontrast (\(sFull))")
        XCTAssertGreaterThan(sFlat, 1.10,
            "Hangknick hängt doch am Diffusions-Kontrast (\(sFlat)) — Doku anpassen")
    }

    // MARK: - Abnahme 4: kein Einebnen, auch im weichsten Gestein

    /// Derselbe Langlauf wie `LongRunCollapse`, aber mit `lithHardBias = −1`: die
    /// Härte ist damit auf der GANZEN Karte in die weiche Hälfte verschoben. Genau
    /// gerechnet: `hard` = Schichtwelle + Provinz − 1, geklemmt → `hard ∈ [−1, 0]`,
    /// also **K ≥ 1.0 überall** (bis 1.6 an den weichsten Stellen) und
    /// Diffusivität ≥ 1.0 (bis 1.45). Es gibt in diesem Arm also kein Gestein
    /// mehr, das langsamer erodiert als das Referenzgestein — der Härtekontrast
    /// bleibt, aber nur noch nach unten. Relief darf nicht einebnen, die Berge
    /// nicht wachsen, der See-Anteil nicht wuchern.
    func testSoftestRockDoesNotFlatten() {
        var c = SimConfig(); c.n = 160; c.world = calibrationWorld; c.lithHardBias = -1
        let t = Terrain(config: c, seed: 1337)
        let maxH0 = t.maxHeight()
        let relief0 = t.landRelief()
        run(t, to: 100_000)
        print("[#12] weichstes Gestein n=160 Seed 1337 100k — Relief \(relief0) → \(t.landRelief()), "
              + "maxH \(maxH0) → \(t.maxHeight()), See-Anteil \(fractionInBasins(t)), "
              + "reliefRobust \(t.landReliefRobust())")
        XCTAssertLessThan(t.maxHeight(), maxH0 + 0.02,
            "Berge wachsen im weichsten Gestein (\(maxH0) → \(t.maxHeight()))")
        XCTAssertGreaterThan(t.landRelief(), 0.30,
            "weichstes Gestein ebnet ein (\(relief0) → \(t.landRelief()))")
        XCTAssertLessThan(fractionInBasins(t), 0.30,
            "See-Anteil wuchert im weichsten Gestein (\(fractionInBasins(t)))")
    }

    // MARK: - Rückwirkung auf bestehende Physik

    /// Die #11-Wächter (`EndorheicEvaporation`) pinnen das Gesteinsfeld AUS, weil
    /// sie die Mechanik an EINEM konkreten Becken prüfen und die Lithologie
    /// mitentscheidet, welches Becken das größte ist. Damit dieses Auspinnen keine
    /// echte Regression verdeckt, prüft dieser Wächter die #11-MECHANIK genau
    /// umgekehrt: **mit** Lithologie, über mehrere Seeds.
    ///
    /// Geprüft wird (a) es entstehen weiterhin Salzpfannen (trockengefallener
    /// Beckenboden mit Kruste) und (b) der Bilanz-Spiegel bleibt ratenbegrenzt:
    /// als Stufenantwort über EINEN Schritt, gepoolt über alle gedeckelten
    /// Becken von vier Seeds (Begründung an der Probe unten).
    ///
    /// Der Wächter läuft seit #277 auf der Eis- und Gürtel-Physik der Produktion:
    /// die beiden Pins (`pinIceBeforeAvalanche`,
    /// `calibrationMeanderBeltSillCutDepths`) standen nur wegen der alten
    /// Ratenprobe hier.
    func testEndorheicMechanicsSurviveLithology() {
        var c = SimConfig(); c.n = 256; c.world = calibrationWorld; c.endorheicEvapRatio = 6   // dryCfg von #11, Lithologie AN
        c.rangeLandform = calibrationRangeLandform  // Großform vor #174
        var ref = c; ref.lithologyEnabled = false                  // derselbe Arm wie der #11-Wächter
        let seeds: [UInt32] = [1337, 42, 2024, 7]

        /// Salzpfannen-Bilanz eines Seeds: (Krustenzellen > 0.5, > 0.9, Becken).
        func playa(_ config: SimConfig, _ seed: UInt32) -> (bed: Int, crusted: Int, basins: Int) {
            let t = Terrain(config: config, seed: seed)
            for _ in 0..<10 { t.step(dtYears: 200) }
            var bed = 0, crusted = 0
            for k in 0..<t.cfg.count where t.endorheicBasin[k] == .dryBed {
                if t.saltCrust[k] > 0.5 { bed += 1 }
                if t.saltCrust[k] > 0.9 { crusted += 1 }
            }
            return (bed, crusted, t.endorheicStats().basins)
        }

        var playaOn = 0, playaOff = 0
        for seed in seeds {
            let on = playa(c, seed), off = playa(ref, seed)
            print("[#12] Lithologie × #11 Seed \(seed) — an: Kruste>0.5 \(on.bed) / >0.9 \(on.crusted) "
                  + "/ Becken \(on.basins); aus: \(off.bed) / \(off.crusted) / \(off.basins)")
            if on.bed > 100 && on.crusted > 20 { playaOn += 1 }
            if off.bed > 100 && off.crusted > 20 { playaOff += 1 }
        }
        // Ohne Pins (seit #277) trägt auf Mac und Linux nur Seed 1337 eine
        // Pfanne, in beiden Armen mit Abstand zu den Schwellen; die Streuung
        // über weitere Seeds ist ungemessen (`docs/lithology-measurements.md`
        // § F). Kippt der Vergleich, Messgröße umbauen statt neu pinnen.
        XCTAssertGreaterThan(playaOn, 0,
            "mit Lithologie entsteht auf keinem Seed mehr eine Salzpfanne — #11 wäre kaputt")
        XCTAssertGreaterThanOrEqual(playaOn, playaOff,
            "Lithologie kostet Salzpfannen-Seeds (an \(playaOn) gegen aus \(playaOff))")

        // Ratenbegrenzung MIT Gesteinsfeld (in #11 ist es ausgepinnt, deshalb
        // steht die Messung hier), als STUFENANTWORT wie
        // `EndorheicEvaporation.testBasinLevelFollowsTargetRateLimited`: einen
        // eingeschwungenen Zustand festhalten, daraus zwei bit-gleiche Terrains
        // laden, beiden dieselbe Ziel-Verschiebung geben (κ 6 → 12) und EINEN
        // Schritt à 20 Jahren rechnen, einmal unbegrenzt (τ = 0), einmal mit
        // τ = 500. Beide Arme sehen dasselbe Gelände, dasselbe Ziel und denselben
        // Vorstand `P` (das Gedächtnis `lakeBalance`), der unbegrenzte Arm steht
        // danach auf dem Ziel. Je Beckenzelle ist deshalb
        //     (L_τ − P) / (L_0 − P) = λ = 1 − e^(−20/500) = 0.0392,
        // und zwar exakt, solange das Becken seinen Vorstand behält. Das ist die
        // Ratenbegrenzung selbst, keine Folge von ihr.
        //
        // Davor stand hier der größte Einzelsprung des mittleren Beckenspiegels
        // über 200 Schritte, relativ zur durchwanderten Spanne (Schranke 0.6),
        // und noch davor der Vergleich mit einem zweiten, unbegrenzten Langlauf.
        // Beide hingen daran, ob im Lauf eine Sill bricht (dann pegelt der
        // Priority-Flood das Becken in einem Schritt um): gemessen 0.206 und
        // 0.474 auf zwei Ständen, und zwei Physik-Änderungen ohne Bezug zum
        // Becken (Lawinen-Abgang des Firns, Schwellen-Kappung des Gürtelbetts)
        // kippten die Probe und wurden per Pin abgefangen (Issue #277,
        // docs/dt-invariance-measurements.md §6). Die abgeschaltete
        // Ratenbegrenzung fing sie dagegen nicht: mit τ = 0 las sie 0.293 (mit
        // den Pins) bzw. 0.313 (ohne), mit τ = 500 0.333 bzw. 0.295. Ein Schritt
        // aus gemeinsamem Zustand hat kein Sill-Ereignis im Weg.
        //
        // Zwei Zahlen, gepoolt über alle Zellen, die in beiden Armen gedeckelt
        // sind:
        // * ANTEIL der Zellen, deren Schritt λ auf 1 % trifft. Die übrigen
        //   liegen in Becken, deren Vorstand sich im Schritt ändert (Becken
        //   wachsen zusammen, teilen sich oder wechseln die Rolle; der Vorstand
        //   wird dort auf [h, Sill] geklemmt, s. `capEndorheicBasins`) — die
        //   Kante, die das Gesteinsfeld häufiger trifft
        //   (docs/lithology-measurements.md §E).
        // * WEG-VERHÄLTNIS Σ|L_τ − P| / Σ|L_0 − P|: wie viel des unbegrenzten
        //   Wegs der begrenzte Arm insgesamt geht, die Zellen neben λ
        //   eingeschlossen.
        // GEMESSEN (Mac, n = 256, je Seed 20×20 J. Vorlauf): Anteil 0.964,
        // Weg-Verhältnis 0.041, 6035 Zellen, unbegrenzter Weg im Mittel 0.0104.
        // Streuung über 8 Seeds × Vorlauf 5/20/60 Schritte × mit/ohne die beiden
        // früheren Pins (48 Welten): Anteil je Seed 0.78 … 1.00, gepoolt über
        // die vier Seeds 0.90 … 0.98; Weg-Verhältnis je Seed 0.039 … 0.072,
        // gepoolt 0.040 … 0.047. Mit den Pins: Anteil 0.972, Verhältnis 0.040.
        // Schranken: Anteil > 0.6 (die Mehrheit der Beckenfläche folgt der EWMA;
        // ein Drittel unter dem kleinsten gepoolten Wert) und Weg-Verhältnis
        // < 0.25 (wie in #11; das Sechsfache von λ, ein Fünftel davon gemessen).
        // Ohne Ratenbegrenzung sind es 0 und 1.0 (Mutationsprobe, Issue #277).
        let lam = Terrain.relaxFraction(dt: 20, tau: 500)
        var cells = 0, onLambda = 0, limitedPath = 0.0, instantPath = 0.0
        for seed in seeds {
            var base = c; base.endorheicResponseYears = 500
            let src = Terrain(config: base, seed: seed)
            for _ in 0..<20 { src.step(dtYears: 20) }
            let snapshot = src.state
            /// Ein Schritt aus dem festgehaltenen Zustand, mit verschobenem Ziel.
            func stepResponse(tau: Double) -> Terrain {
                var rc = base
                rc.endorheicResponseYears = tau
                rc.endorheicEvapRatio = 12 // Ziel-Stufe: trockeneres Klima
                let t = Terrain(allocating: rc, seed: seed)
                t.restore(snapshot)
                t.step(dtYears: 20)
                return t
            }
            let instant = stepResponse(tau: 0), limited = stepResponse(tau: 500)
            let before = snapshot.lakeBalance
            let levelInstant = instant.state.lakeBalance, levelLimited = limited.state.lakeBalance
            var seedCells = 0, seedOnLambda = 0, seedLimited = 0.0, seedInstant = 0.0
            for k in 0..<c.count where instant.endorheicBasin[k] != .none
                                       && limited.endorheicBasin[k] != .none {
                let full = levelInstant[k] - before[k], part = levelLimited[k] - before[k]
                seedLimited += abs(part); seedInstant += abs(full)
                // Bewegt der unbegrenzte Arm den Spiegel nicht, misst die Zelle
                // nichts über die Ratenbegrenzung (`part == 0` läge sonst
                // trivial „auf λ“); sie zählt nur im Weg mit.
                guard abs(full) > 1e-12 else { continue }
                seedCells += 1
                if abs(part - lam * full) <= 0.01 * lam * abs(full) { seedOnLambda += 1 }
            }
            print(String(format: "[#12] Lithologie × #11 Stufenantwort Seed %u — %d Zellen, "
                         + "auf λ %.3f, Weg τ=500 %.5f / τ=0 %.5f = %.4f",
                         seed, seedCells, Double(seedOnLambda) / Double(max(1, seedCells)),
                         seedLimited / Double(max(1, seedCells)),
                         seedInstant / Double(max(1, seedCells)),
                         seedLimited / max(1e-12, seedInstant)))
            cells += seedCells; onLambda += seedOnLambda
            limitedPath += seedLimited; instantPath += seedInstant
        }
        let share = Double(onLambda) / Double(max(1, cells))
        let pathRatio = limitedPath / max(1e-12, instantPath)
        print(String(format: "[#12] Lithologie × #11 Stufenantwort gepoolt — %d Zellen, auf λ %.3f "
                     + "(λ = %.4f), Weg-Verhältnis %.4f, unbegrenzter Weg %.5f",
                     cells, share, lam, pathRatio, instantPath / Double(max(1, cells))))
        XCTAssertGreaterThan(cells, 2000,
            "kaum gedeckelte Beckenfläche (\(cells) Zellen) — die Stufenantwort wäre leer")
        XCTAssertGreaterThan(instantPath / Double(max(1, cells)), 0.003,
            "das Ziel hat sich kaum verschoben — die Stufenantwort wäre leer")
        XCTAssertGreaterThan(share, 0.6,
            "mit Gesteinsfeld folgt nur noch \(share) der Beckenfläche der Ratenbegrenzung λ = \(lam)")
        XCTAssertLessThan(pathRatio, 0.25,
            "Bilanz-Spiegel folgt der Ziel-Stufe mit Gesteinsfeld fast unbegrenzt "
            + "(\(limitedPath) gegen \(instantPath))")
    }

    /// Gegenprobe zur Weich-Grenze: mit Bias +1 liegt die Härte spiegelbildlich in
    /// der harten Hälfte (`hard ∈ [0, 1]` → **K ≤ 1.0 überall**, bis 0.4 an den
    /// härtesten Stellen). Die Landschaft darf dabei nicht in die andere Richtung
    /// weglaufen (unerodierbare Insel → Relief-Runaway, Becken entwässern nie).
    func testHardestRockDoesNotRunAway() {
        var c = SimConfig(); c.n = 160; c.world = calibrationWorld; c.lithHardBias = 1
        let t = Terrain(config: c, seed: 1337)
        let maxH0 = t.maxHeight()
        run(t, to: 100_000)
        print("[#12] härtestes Gestein n=160 Seed 1337 100k — Relief \(t.landRelief()), "
              + "maxH \(maxH0) → \(t.maxHeight()), See-Anteil \(fractionInBasins(t))")
        XCTAssertLessThan(t.maxHeight(), maxH0 + 0.02,
            "Berge wachsen im härtesten Gestein (\(maxH0) → \(t.maxHeight()))")
        XCTAssertLessThan(fractionInBasins(t), 0.30,
            "See-Anteil wuchert im härtesten Gestein (\(fractionInBasins(t)))")
    }
}
