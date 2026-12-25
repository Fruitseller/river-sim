import Foundation
@testable import SimCore

/// Kennzahlen der Mündungen und Deltas (Issue #174, Abnahmepunkt 26), gelesen
/// von `DeltaTests`. Messreihe: `docs/zielbild-measurements.md` § Delta.
enum DeltaMetrics {

    struct Mouth {
        /// Letzte Landzelle des D8-Laufs.
        let cell: Int
        let discharge: Double
        /// Abflussrichtung (Einheitsvektor, gemittelt über die letzten Zellen).
        let dir: (x: Double, z: Double)
    }

    struct Shape {
        /// Distributäre: 1 + größte Zahl von Inseln, die ein Bogen um die
        /// Mündung quert (k Inseln nebeneinander teilen das Wasser in k + 1
        /// Rinnen). Ohne Insel 1 (die Mündung selbst).
        var arms = 1
        /// Sandinseln (≥ `islandMinCells`): Zahl und Fläche in Zellen.
        var islands = 0
        var islandCells = 0
    }

    /// Radius der Delta-Zone um die Mündung (Zellen) — größer als der Baum
    /// des Delta-Passes reicht.
    static let deltaZoneRadius = 45
    /// Kleinste Insel, die zählt (Zellen): darunter Sprenkel, keine Sandinsel.
    static let islandMinCells = 6

    /// Form der Mündung `m`.
    static func shape(_ t: Terrain, _ m: Mouth) -> Shape {
        let n = t.cfg.n, sea = t.cfg.sea
        var s = Shape()
        let mi = m.cell % n, mj = m.cell / n
        // Inseln: Land in der Delta-Zone ohne Verbindung zu Land außerhalb.
        let R = deltaZoneRadius
        var label = [Int: Int]()        // Zelle → Insel-Nummer (−1 = Festland)
        var sizes: [Int] = []
        for dj in -R...R { for di in -R...R where di * di + dj * dj <= R * R {
            let i0 = mi + di, j0 = mj + dj
            guard i0 >= 1, i0 < n - 1, j0 >= 1, j0 < n - 1 else { continue }
            let start = j0 * n + i0
            guard t.h[start] > sea, label[start] == nil else { continue }
            var comp = [start], stack = [start]
            label[start] = -2
            var mainland = false
            while let k = stack.popLast() {
                for nb in [k - 1, k + 1, k - n, k + n] where t.h[nb] > sea {
                    let ni = nb % n - mi, nj = nb / n - mj
                    if ni * ni + nj * nj > R * R || nb % n < 1 || nb % n >= n - 1
                        || nb / n < 1 || nb / n >= n - 1 { mainland = true; continue }
                    if label[nb] == nil { label[nb] = -2; comp.append(nb); stack.append(nb) }
                }
            }
            let id = (!mainland && comp.count >= islandMinCells) ? sizes.count : -1
            if id >= 0 { sizes.append(comp.count) }
            for k in comp { label[k] = id }
        } }
        s.islands = sizes.count
        s.islandCells = sizes.reduce(0, +)
        // Bögen um die Mündung (seewärts ±100°): gequerte Inseln zählen.
        let base = atan2(m.dir.z, m.dir.x)
        for radius in 3...R {
            var crossed = 0, last = -3
            for a in stride(from: -100.0, through: 100.0, by: 0.5) {
                let ang = base + a * .pi / 180
                let i = Int((Double(mi) + cos(ang) * Double(radius)).rounded())
                let j = Int((Double(mj) + sin(ang) * Double(radius)).rounded())
                guard i >= 0, i < n, j >= 0, j < n else { continue }
                let k = j * n + i
                let id = t.h[k] > sea ? (label[k] ?? -1) : -3
                if id >= 0 && id != last { crossed += 1 }
                last = id
            }
            s.arms = max(s.arms, crossed + 1)
        }
        return s
    }
}
