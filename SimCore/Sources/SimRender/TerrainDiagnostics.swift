import Foundation
import SimCore

/// Entwicklungs-Diagnose des Geländes (Issue #53 aus `SimNode` ausgelagert):
/// Kennzahlen-Vertrag für die Anzeige und die Differenz-Karte gegen einen
/// gesetzten Vergleichspunkt.
///
/// Der Vergleichspunkt ist der einzige Zustand hier — er macht sichtbar, ob
/// Relief durch Abtragung nur freigelegt oder durch Hebung/Ablagerung wirklich
/// aufgebaut wird. Die REGEL-Formeln (Relief-Signal, Servo, Gratkrümmung)
/// kommen aus SimCore selbst: die Anzeige darf sie nicht duplizieren, sonst
/// zeigt sie etwas anderes als wirkt.
public final class TerrainDiagnostics {
    public init() {}


    private var referenceHeights: [Double] = []
    private var referenceYear = 0.0

    /// Setzt den Vergleichspunkt auf den aktuellen Zustand. Das ist besonders
    /// nach manuellem Einebnen nützlich: danach zeigt die Differenzkarte
    /// ausschließlich, was die Simulation selbst auf- oder abgebaut hat.
    public func capture(_ terrain: Terrain) {
        referenceHeights = terrain.h
        referenceYear = terrain.years
    }

    /// Diagnose-Kennzahlen für die Anzeige, Name → Wert (Float32). `SimNode`
    /// reicht sie als Dictionary weiter, `Main.gd` liest sie nach Namen
    /// (Wächter: `SimCoreTests/DiagStatsContractTests.swift`). Leeres Terrain
    /// liefert ein leeres Dictionary.
    ///
    /// Neben Höhe (`min`, `mean`, `max`) und Landrelief (`relief`): Differenz
    /// zum Vergleichspunkt (`delta_mean`, `delta_max`, Volumen unter/über der
    /// Referenz und netto, größter Abtrag/Aufbau einer Zelle), Relief-Servo und
    /// abklingende Hebung U(t) je 100 J. (`servo`, `uplift`), Reliefziel,
    /// Referenzjahr, ungültige Zellen (`invalid`), robustes Relief-Signal
    /// (`relief_signal`, das REGELSIGNAL des Servo-Bodens, p95 − Median),
    /// mittlere Grat-Krümmung (`ridge_curvature`, Alterungs-Kennzahl: negativ =
    /// spitz, → 0 = rund) und Talseitenrelief (`relief_low`, Median − p05, die
    /// Gegenprobe zum Regelsignal).
    public func stats(_ terrain: Terrain) -> [String: Float] {
        let h = terrain.h
        guard !h.isEmpty else { return [:] }
        if referenceHeights.count != h.count { capture(terrain) }
        let reference = referenceHeights

        var minimum = Double.greatestFiniteMagnitude
        var maximum = -Double.greatestFiniteMagnitude
        var referenceMaximum = -Double.greatestFiniteMagnitude
        var sum = 0.0, referenceSum = 0.0
        var belowReference = 0.0, aboveReference = 0.0
        var maxRemoved = 0.0, maxAdded = 0.0
        var valid = 0, invalid = 0
        h.withUnsafeBufferPointer { hb in
            reference.withUnsafeBufferPointer { rb in
                for k in 0..<h.count {
                    let value = hb[k], baseline = rb[k]
                    guard value.isFinite && baseline.isFinite else { invalid += 1; continue }
                    minimum = min(minimum, value)
                    maximum = max(maximum, value)
                    referenceMaximum = max(referenceMaximum, baseline)
                    sum += value
                    referenceSum += baseline
                    valid += 1
                    let delta = value - baseline
                    if delta >= 0 {
                        aboveReference += delta
                        maxAdded = max(maxAdded, delta)
                    } else {
                        belowReference -= delta
                        maxRemoved = max(maxRemoved, -delta)
                    }
                }
            }
        }
        if valid == 0 {
            minimum = 0; maximum = 0; referenceMaximum = 0
        }
        let divisor = Double(max(1, valid))
        let cellArea = terrain.cfg.cellSize * terrain.cfg.cellSize
        let relief = terrain.landRelief()
        // Regelsignal, Talseiten-Gegenprobe und Servo-Wert kommen aus SimCore
        // selbst — die Anzeige darf die Formeln nicht duplizieren, sonst zeigt sie
        // etwas anderes als wirkt.
        //
        // Alle drei hängen am SELBEN Quantil-Tripel der Landhöhen (p05, Median,
        // p95), deshalb EIN Histogramm-Pass statt drei: `landReliefRobust()`,
        // `landReliefLow()` und `reliefServoRate()` zählten je einen eigenen und
        // warfen die andere Hälfte weg — dieselbe Verteilung dreimal für dieselbe
        // Anzeige, gemessen ~1.4 ms je Pass bei n = 832 (`Terrain.updateHeightBands`).
        // `Terrain.landHeightQuantiles` ist genau für diesen Fall gebaut; die
        // angezeigten Werte sind unverändert.
        let halves = Terrain.landHeightQuantiles(heights: h, sea: terrain.cfg.sea)
        let reliefSignal = halves.high
        // Talseiten-Gegenprobe (Issue #26): das Regelsignal ist die HOCHseite
        // (p95 − Median). Nach einer großflächigen Einebnung bleibt sie lange
        // bei ~0, während sich die Fläche längst nach UNTEN differenziert —
        // ohne die zweite Hälfte liest die Diagnose das als „keine Erholung".
        let reliefLow = halves.low
        let servo = terrain.reliefServoRate(reliefSignal: reliefSignal)
        return [
            "min": Float(minimum),
            "mean": Float(sum / divisor),
            "max": Float(maximum),
            "relief": Float(relief),
            "delta_mean": Float((sum - referenceSum) / divisor),
            "delta_max": Float(maximum - referenceMaximum),
            "below_reference_volume": Float(belowReference * cellArea),
            "above_reference_volume": Float(aboveReference * cellArea),
            "net_volume": Float((aboveReference - belowReference) * cellArea),
            "max_removed": Float(maxRemoved),
            "max_added": Float(maxAdded),
            "servo": Float(servo),
            "uplift": Float(terrain.upliftDecayRatePer100y()),
            "relief_target": Float(terrain.cfg.reliefTarget),
            "reference_year": Float(referenceYear),
            "invalid": Float(invalid),
            "relief_signal": Float(reliefSignal),
            "ridge_curvature": Float(terrain.ridgeCurvature()),
            "relief_low": Float(reliefLow),
        ]
    }

    /// Blau = unter der Referenz, hellgrau = unverändert, Rot = darüber. `scale`
    /// ist die Höhenänderung, bei der die Farbe voll gesättigt ist.
    public func differenceBytes(_ terrain: Terrain, scale: Double) -> [UInt8] {
        let h = terrain.h
        guard !h.isEmpty else { return [] }
        if referenceHeights.count != h.count { capture(terrain) }
        let reference = referenceHeights
        // Konstante zuerst: max(x, y) = y >= x ? y : x — bei scale = NaN greift so
        // der sichere Default statt dass NaN durchwischt.
        let safeScale = max(1e-9, scale)
        var out = [UInt8](repeating: 255, count: h.count * 4)
        h.withUnsafeBufferPointer { hb in
        reference.withUnsafeBufferPointer { rb in
        out.withUnsafeMutableBufferPointer { ob in
            // Bei fehlender Pufferadresse defensiv abbrechen statt per Force-Unwrap zu trappen.
            guard let ph = hb.baseAddress, let pref = rb.baseAddress, let pout = ob.baseAddress else { return }
            parallelChunks(h.count) { lo, hi in
                for k in lo..<hi {
                    let delta = ph[k] - pref[k]
                    let amount = delta.isFinite
                        ? sqrt(clamp01(abs(delta) / safeScale))
                        : 1
                    let neutral = 0.78
                    let r: Double, g: Double, b: Double
                    if !delta.isFinite {
                        (r, g, b) = (1.0, 0.0, 1.0) // Magenta = ungültiger Höhenwert
                    } else if delta >= 0 {
                        (r, g, b) = (neutral + 0.17 * amount,
                                     neutral - 0.55 * amount,
                                     neutral - 0.58 * amount)
                    } else {
                        (r, g, b) = (neutral - 0.58 * amount,
                                     neutral - 0.25 * amount,
                                     neutral + 0.17 * amount)
                    }
                    let o = k * 4
                    pout[o] = byte01(r)
                    pout[o + 1] = byte01(g)
                    pout[o + 2] = byte01(b)
                }
            }
        }}}
        return out
    }
}
