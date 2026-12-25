/// Die Kommandozeile von `simperf`. Was sie nicht versteht, ist ein Fehler: Mit einer stillen
/// Vorgabe misst der Lauf etwas anderes, als der Aufruf sagt (`--dt 0,2` lief mit `dt = 100`).
struct Arguments {
    struct Problem: Error, CustomStringConvertible {
        let description: String
    }

    /// Gitter-Paarung; ohne Angabe die der Produktion.
    var n: Int?
    var world: Double?
    var seed: UInt32 = 1337
    var warmup = 100
    var warmupDt = 100.0
    var dt = 100.0
    var steps = 30
    var repeats = 1
    var hash = false
    var noProfile = false
    var noAvalanche = false

    init(_ raw: [String]) throws {
        var rest = raw[...]
        func number<T: LosslessStringConvertible & Comparable>(_ name: String, in range: ClosedRange<T>) throws -> T {
            guard let text = rest.popFirst() else { throw Problem(description: "\(name) braucht einen Wert") }
            guard let value = T(text), range.contains(value) else {
                throw Problem(description: "\(name) \(text): erwartet \(T.self) ab \(range.lowerBound)")
            }
            return value
        }
        while let name = rest.popFirst() {
            switch name {
            case "--n": n = try number(name, in: 2...Int.max)
            case "--world": world = try number(name, in: 1...Double.greatestFiniteMagnitude)
            case "--seed": seed = try number(name, in: 0...UInt32.max)
            case "--warmup": warmup = try number(name, in: 0...Int.max)
            case "--warmup-dt": warmupDt = try number(name, in: 0...Double.greatestFiniteMagnitude)
            case "--dt": dt = try number(name, in: 0...Double.greatestFiniteMagnitude)
            case "--steps": steps = try number(name, in: 0...Int.max)
            case "--repeat": repeats = try number(name, in: 1...Int.max)
            case "--hash": hash = true
            case "--no-profile": noProfile = true
            case "--no-avalanche": noAvalanche = true
            default: throw Problem(description: "\(name) gibt es nicht")
            }
        }
        // Vergeht keine Zeit, gibt es nichts zu messen, aber einen Fingerabdruck.
        if (steps == 0 || dt == 0) && !hash { throw Problem(description: "--steps 0 und --dt 0 gehen nur mit --hash") }
    }
}
