import Foundation
import SimCore
import SimRender

// C-ABI über einer `WorldSession`, das Gegenstück zu `SimNode` für den
// Rust-Prozess. Bewusst dünn: Argumente prüfen, Aufruf weiterreichen, Werte
// kopieren. Den Vertrag (Threads, Fehler, Einheiten) hält
// `include/river_sim_bridge.h`, hier steht er nicht noch einmal. Das Abwarten
// eines laufenden Schritts erledigt die Sitzung.

/// Ohne Frame-Abnehmer: der Hintergrund-Schritt rechnet nur die Welt.
private typealias Session = WorldSession<Void>

private let ok: Int32 = 0
private let errArgument: Int32 = -1
private let errStep: Int32 = -2
private let errIO: Int32 = -3

// MARK: - Fehler

private let errorKey = "river-sim.bridge.last-error"

private func fail(_ code: Int32, _ message: String) -> Int32 {
    Thread.current.threadDictionary[errorKey] = message
    return code
}

@_cdecl("rsb_last_error")
public func rsbLastError(_ buffer: UnsafeMutablePointer<CChar>?, _ capacity: Int64) -> Int64 {
    let message = (Thread.current.threadDictionary[errorKey] as? String ?? "").utf8CString
    if let buffer, capacity >= message.count {
        message.withUnsafeBufferPointer { buffer.update(from: $0.baseAddress!, count: $0.count) }
    }
    return Int64(message.count)
}

// MARK: - Handle

/// Die Sitzung hinter `handle`, ohne Besitz zu übernehmen.
private func session(_ handle: UnsafeRawPointer?) -> Session? {
    guard let handle else {
        _ = fail(errArgument, "Welt-Handle ist NULL")
        return nil
    }
    return Unmanaged<Session>.fromOpaque(handle).takeUnretainedValue()
}

/// Negativ = Einlauf der Produktion; `nil` (mit Meldung) = keine Zahl.
private func settle(_ years: Double) -> Double? {
    guard years.isFinite else {
        _ = fail(errArgument, "Einlauf \(years) ist keine endliche Zahl")
        return nil
    }
    return years < 0 ? SimConfig.productionSettleYears : years
}

@_cdecl("rsb_create")
public func rsbCreate(_ seed: UInt32, _ n: Int32, _ settleYears: Double) -> UnsafeMutableRawPointer? {
    guard let settleYears = settle(settleYears) else { return nil }
    var config = SimConfig.production
    if n != 0 {
        guard (64...4096).contains(n) else {
            _ = fail(errArgument, "Gitter n = \(n), erlaubt sind 0 (Produktion) und 64…4096")
            return nil
        }
        // `n` und `world` nur zusammen: die Zellgröße trägt die Kalibrierung.
        let cell = config.cellSize
        config.n = Int(n)
        config.world = cell * Double(n - 1)
    }
    let session = Session(config: config, seed: seed, settleYears: settleYears)
    return Unmanaged.passRetained(session).toOpaque()
}

@_cdecl("rsb_destroy")
public func rsbDestroy(_ handle: UnsafeMutableRawPointer?) {
    guard let handle else { return }
    Unmanaged<Session>.fromOpaque(handle).release()
}

@_cdecl("rsb_generate")
public func rsbGenerate(_ handle: UnsafeMutableRawPointer?, _ seed: UInt32, _ settleYears: Double) -> Int32 {
    guard let session = session(handle), let settleYears = settle(settleYears) else { return errArgument }
    session.generate(seed: seed, settleYears: settleYears)
    return ok
}

// MARK: - Schritt

/// `Terrain.step` macht aus ungültigen Zeitschritten still einen No-op; über
/// die Grenze ist das ein Fehler.
private func checkYears(_ years: Double) -> Bool {
    if years.isFinite, years > 0 { return true }
    _ = fail(errArgument, "Zeitschritt \(years) ist nicht endlich und positiv")
    return false
}

@_cdecl("rsb_step")
public func rsbStep(_ handle: UnsafeMutableRawPointer?, _ years: Double) -> Int32 {
    guard let session = session(handle), checkYears(years) else { return errArgument }
    session.step(years: years)
    return ok
}

@_cdecl("rsb_begin_step")
public func rsbBeginStep(_ handle: UnsafeMutableRawPointer?, _ years: Double) -> Int32 {
    guard let session = session(handle), checkYears(years) else { return errArgument }
    guard session.beginStep(years: years) else {
        return fail(errStep, "Der vorige Schritt ist noch unterwegs, erst rsb_finish_step")
    }
    return ok
}

@_cdecl("rsb_step_ready")
public func rsbStepReady(_ handle: UnsafeRawPointer?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    return session.stepReady ? 1 : 0
}

@_cdecl("rsb_step_in_flight")
public func rsbStepInFlight(_ handle: UnsafeRawPointer?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    return session.stepInFlight ? 1 : 0
}

@_cdecl("rsb_finish_step")
public func rsbFinishStep(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    guard session.finishStep() != nil else { return fail(errStep, "Es ist kein Schritt unterwegs") }
    return ok
}

// MARK: - Pinsel

@_cdecl("rsb_brush")
public func rsbBrush(_ handle: UnsafeMutableRawPointer?, _ tool: Int32, _ x: Double, _ z: Double,
                     _ radius: Double, _ strength: Double, _ target: Double) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    guard let brush = BrushTool(rawValue: Int(tool)) else {
        return fail(errArgument, "Unbekanntes Werkzeug \(tool)")
    }
    let config = session.config
    // Außerhalb dieser Grenzen macht `BrushTool.apply` still nichts.
    guard x.isFinite, z.isFinite, strength.isFinite, target.isFinite,
          radius > 0, radius <= config.world else {
        return fail(errArgument, "Pinsel: Werte müssen endlich sein, Radius in (0, \(config.world)]")
    }
    let half = config.world / 2
    session.brush(brush, gx: (x + half) / config.cellSize, gz: (z + half) / config.cellSize,
                  radiusWorld: radius, strength: strength, target: target)
    return ok
}

@_cdecl("rsb_recompute_flow")
public func rsbRecomputeFlow(_ handle: UnsafeMutableRawPointer?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    session.recomputeFlow()
    return ok
}

// MARK: - Spielstand

private func describe(_ error: Error) -> String {
    (error as? SnapshotError)?.description ?? error.localizedDescription
}

@_cdecl("rsb_save")
public func rsbSave(_ handle: UnsafeMutableRawPointer?, _ path: UnsafePointer<CChar>?) -> Int64 {
    guard let session = session(handle) else { return Int64(errArgument) }
    guard let path else { return Int64(fail(errArgument, "Pfad ist NULL")) }
    do {
        return Int64(try session.save(to: String(cString: path)))
    } catch {
        return Int64(fail(errIO, describe(error)))
    }
}

@_cdecl("rsb_load")
public func rsbLoad(_ handle: UnsafeMutableRawPointer?, _ path: UnsafePointer<CChar>?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    guard let path else { return fail(errArgument, "Pfad ist NULL") }
    do {
        try session.load(from: String(cString: path))
        return ok
    } catch {
        return fail(errIO, describe(error))
    }
}

// MARK: - Kennzahlen

@_cdecl("rsb_year")
public func rsbYear(_ handle: UnsafeRawPointer?) -> Double { session(handle)?.year ?? .nan }

@_cdecl("rsb_grid_size")
public func rsbGridSize(_ handle: UnsafeRawPointer?) -> Int32 {
    session(handle).map { Int32($0.config.n) } ?? errArgument
}

@_cdecl("rsb_world_size")
public func rsbWorldSize(_ handle: UnsafeRawPointer?) -> Double { session(handle)?.config.world ?? .nan }

@_cdecl("rsb_cell_size")
public func rsbCellSize(_ handle: UnsafeRawPointer?) -> Double { session(handle)?.config.cellSize ?? .nan }

@_cdecl("rsb_sea_level")
public func rsbSeaLevel(_ handle: UnsafeRawPointer?) -> Double { session(handle)?.config.sea ?? .nan }

@_cdecl("rsb_height_scale")
public func rsbHeightScale() -> Double { RenderContract.heightScale }

@_cdecl("rsb_fingerprint")
public func rsbFingerprint(_ handle: UnsafeRawPointer?, _ out: UnsafeMutablePointer<UInt64>?) -> Int32 {
    guard let session = session(handle) else { return errArgument }
    guard let out else { return fail(errArgument, "Ausgabe-Zeiger ist NULL") }
    out.pointee = session.fingerprint()
    return ok
}

// MARK: - Felder

/// C-Namen der Felder wie im Szenen-Export (`sim_…`), einmal angelegt und nie
/// freigegeben: der Aufrufer darf den Zeiger behalten. `nonisolated(unsafe)`:
/// unveränderlich nach der (atomaren) Initialisierung, nur der Zeigertyp ist
/// nicht `Sendable`.
private nonisolated(unsafe) let fieldNames: [UnsafePointer<CChar>] =
    WorldField.all.map { UnsafePointer(strdup("sim_\($0.name)")!) }

@_cdecl("rsb_field_count")
public func rsbFieldCount() -> Int32 { Int32(WorldField.all.count) }

@_cdecl("rsb_field_info")
public func rsbFieldInfo(_ index: Int32, _ name: UnsafeMutablePointer<UnsafePointer<CChar>?>?,
                         _ element: UnsafeMutablePointer<Int32>?,
                         _ components: UnsafeMutablePointer<Int32>?,
                         _ isGrid: UnsafeMutablePointer<Int32>?) -> Int32 {
    guard WorldField.all.indices.contains(Int(index)) else {
        return fail(errArgument, "Feld-Index \(index) außerhalb 0..<\(WorldField.all.count)")
    }
    let field = WorldField.all[Int(index)]
    name?.pointee = fieldNames[Int(index)]
    element?.pointee = switch field.element {
    case .f32: 0
    case .i32: 1
    case .u32: 2
    case .u8: 3
    }
    components?.pointee = Int32(field.components)
    isGrid?.pointee = field.isGrid ? 1 : 0
    return ok
}

@_cdecl("rsb_read_field")
public func rsbReadField(_ handle: UnsafeRawPointer?, _ name: UnsafePointer<CChar>?,
                         _ buffer: UnsafeMutableRawPointer?, _ capacity: Int64) -> Int64 {
    guard let session = session(handle) else { return Int64(errArgument) }
    guard let name, let index = fieldNames.firstIndex(where: { strcmp($0, name) == 0 }) else {
        return Int64(fail(errArgument, "Unbekanntes Feld „\(name.map { String(cString: $0) } ?? "NULL")“"))
    }
    switch session.values(of: WorldField.all[index]) {
    case let .f64(v): return copy(v, buffer, capacity) { Float($0) }
    case let .f32(v): return copy(v, buffer, capacity) { $0 }
    case let .i32(v): return copy(v, buffer, capacity) { $0 }
    case let .u32(v): return copy(v, buffer, capacity) { $0 }
    case let .u8(v): return copy(v, buffer, capacity) { $0 }
    case let .bool(v): return copy(v, buffer, capacity) { $0 ? UInt8(1) : UInt8(0) }
    }
}

/// Schreibt `values` nach Elementtyp gewandelt; Rückgabe: benötigte Bytes.
@inline(__always)
private func copy<T, Out: BitwiseCopyable>(_ values: [T], _ buffer: UnsafeMutableRawPointer?,
                                           _ capacity: Int64, _ convert: (T) -> Out) -> Int64 {
    let stride = MemoryLayout<Out>.stride
    let bytes = Int64(values.count * stride)
    guard let buffer, capacity >= bytes else { return bytes }
    values.withUnsafeBufferPointer { source in
        for k in source.indices {
            buffer.storeBytes(of: convert(source[k]), toByteOffset: k * stride, as: Out.self)
        }
    }
    return bytes
}
