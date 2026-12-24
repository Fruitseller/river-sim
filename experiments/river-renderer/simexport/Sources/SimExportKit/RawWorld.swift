import Foundation

/// Liest das Feld-Inventar einer `.rsworld`-Datei so, wie es in der Datei
/// steht: Name, Elementtyp und Werte je Feld, dazu der Skalar-Block.
///
/// Warum ein eigener Leser neben `WorldSnapshot.decode`: rund ein Drittel des
/// Inventars (`lithErodeK`, `lithBed`, `lithProvince`, `riparian`,
/// `lakeBalance`, `playaBed`, `order`, `floodParent`, `isChannel`,
/// `streamRate`, `regenPending`, `seed`, die Zähler) ist an `Terrain` nicht
/// öffentlich. Das Speicherformat ist dagegen selbstbeschreibend (Feldnamen und
/// Typen reisen mit, Kopf in `WorldSnapshot.swift`). Ein Feld, das künftig ins
/// Inventar kommt, exportiert dieser Leser deshalb ohne Änderung. Zugleich ist er
/// die Gegenprobe zur Brücke, die dieselben Felder aus der laufenden Welt liest
/// (`crates/simbridge/tests/world.rs`).
///
/// Geprüft wird hier nur, was dieser Leser selbst braucht. Die volle Prüfung
/// (Prüfsumme, Config, Feldnamen und -längen, Mäander-Invarianten) macht
/// vorher `WorldSnapshot.decode` auf denselben Bytes; `SimExport` ruft beide.
struct RawWorld {
    enum Kind: UInt8 { case f64 = 0, i32 = 1, u8 = 2, bool = 3 }

    enum Values {
        case f64([Double])
        case i32([Int32])
        case u8([UInt8])
        case bool([UInt8])   // 0/1 wie in der Datei

        var count: Int {
            switch self {
            case let .f64(v): v.count
            case let .i32(v): v.count
            case let .u8(v), let .bool(v): v.count
            }
        }
    }

    struct Field {
        let name: String
        let values: Values
    }

    /// Kopf: Magic, Version, Nutzdatenlänge, Prüfsumme (28 Byte).
    static let headerLength = 28

    var seed: UInt32 = 0
    var years: Double = 0
    var dropsEmitted: UInt64 = 0
    var dropCarry: Double = 0
    var beltCouplingCarry: Double = 0
    var flowStepCount: UInt32 = 0
    var disturbActive = false
    /// Höhenbänder in Dateireihenfolge (die Namen liefert `Terrain.heightBands`).
    var heightBands: [Double] = []
    /// Alle Felder in Dateireihenfolge.
    var fields: [Field] = []

    init(_ data: Data) throws {
        var r = Reader(data)
        _ = try r.take(Self.headerLength)
        _ = try r.blob()                       // Config (binäres Plist)
        seed = try r.u32()
        years = try r.f64()
        dropsEmitted = try r.u64()
        dropCarry = try r.f64()
        beltCouplingCarry = try r.f64()
        flowStepCount = try r.u32()
        disturbActive = try r.u8() != 0
        heightBands = try (0..<8).map { _ in try r.f64() }
        let fieldCount = Int(try r.u32())
        for _ in 0..<fieldCount {
            let name = String(decoding: try r.blob(), as: UTF8.self)
            guard let kind = Kind(rawValue: try r.u8()) else {
                throw ExportError.badWorld("Feld „\(name)“: unbekannter Elementtyp")
            }
            let constant: Bool
            switch try r.u8() {
            case 0: constant = false
            case 1: constant = true
            default: throw ExportError.badWorld("Feld „\(name)“: unbekannte Kodierung")
            }
            let count = Int(try r.u32())
            let stored = constant && count > 0 ? 1 : count
            let values: Values
            switch kind {
            case .f64: values = .f64(Self.expand(try r.block(stored, Double.self), count))
            case .i32: values = .i32(Self.expand(try r.block(stored, Int32.self), count))
            case .u8: values = .u8(Self.expand(try r.block(stored, UInt8.self), count))
            case .bool: values = .bool(Self.expand(try r.block(stored, UInt8.self), count))
            }
            fields.append(Field(name: name, values: values))
        }
        // Mäander und Altarme folgen; die liest `SimExport` aus dem Terrain.
    }

    private static func expand<T>(_ v: [T], _ count: Int) -> [T] {
        v.count == count ? v : [T](repeating: v[0], count: count)
    }

    /// Lesender Zeiger mit Längenprüfung je Zugriff (Little-Endian; dass der
    /// Host LE ist, hat `WorldSnapshot.decode` vorher geprüft).
    private struct Reader {
        let data: Data
        var offset = 0
        init(_ data: Data) { self.data = data }

        mutating func take(_ n: Int) throws -> Data {
            guard n >= 0, data.count - offset >= n else {
                throw ExportError.badWorld("Datei endet vorzeitig (Byte \(offset), \(n) Byte erwartet)")
            }
            let start = data.startIndex + offset
            offset += n
            return data[start..<(start + n)]
        }
        mutating func block<T>(_ count: Int, _: T.Type) throws -> [T] {
            let bytes = try take(count * MemoryLayout<T>.stride)
            return [T](unsafeUninitializedCapacity: count) { buf, done in
                _ = bytes.copyBytes(to: buf)
                done = count
            }
        }
        mutating func u8() throws -> UInt8 { try block(1, UInt8.self)[0] }
        mutating func u32() throws -> UInt32 { UInt32(littleEndian: try block(1, UInt32.self)[0]) }
        mutating func u64() throws -> UInt64 { UInt64(littleEndian: try block(1, UInt64.self)[0]) }
        mutating func f64() throws -> Double { Double(bitPattern: try u64()) }
        mutating func blob() throws -> Data { try take(Int(try u32())) }
    }
}
