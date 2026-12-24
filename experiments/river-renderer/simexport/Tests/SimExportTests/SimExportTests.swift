import Foundation
import XCTest
import SimCore
@testable import SimExportKit

/// Kleine Welt (n = 64, Zellgröße der Produktion), einmal erzeugt und
/// gespeichert; jeder Test exportiert in einen eigenen Ordner.
private enum Fixture {
    static let dir: URL = {
        let d = FileManager.default.temporaryDirectory
            .appendingPathComponent("simexport-tests-\(ProcessInfo.processInfo.processIdentifier)")
        try? FileManager.default.removeItem(at: d)
        try! FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }()

    /// Gealtert, damit Mäander, Stream-Map und Bankalter etwas tragen.
    nonisolated(unsafe) static let terrain: Terrain = {
        var cfg = SimConfig.production
        let cell = cfg.cellSize
        cfg.n = 64
        cfg.world = cell * 63
        let t = Terrain(config: cfg, seed: 7)
        for _ in 0..<4 { t.step(dtYears: 100) }
        return t
    }()

    static let worldPath: String = {
        let p = dir.appendingPathComponent("world.rsworld").path
        try! WorldSnapshot.write(terrain, to: p)
        return p
    }()

    static func exportDir(_ name: String) -> URL {
        let d = dir.appendingPathComponent(name)
        try? FileManager.default.removeItem(at: d)
        return d
    }
}

private func manifest(_ dir: URL) throws -> [String: Any] {
    let data = try Data(contentsOf: dir.appendingPathComponent("manifest.json"))
    return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
}

private func buffer<T>(_ dir: URL, _ name: String, _: T.Type) throws -> [T] {
    let data = try Data(contentsOf: dir.appendingPathComponent("buffers/\(name).bin"))
    let count = data.count / MemoryLayout<T>.stride
    return [T](unsafeUninitializedCapacity: count) { buf, done in
        _ = data.copyBytes(to: buf)
        done = count
    }
}

final class SimExportTests: XCTestCase {
    func testExportWritesInventoryWithConsistentManifest() throws {
        let out = Fixture.exportDir("full")
        let report = try SimExport.run(worldPath: Fixture.worldPath, exportDir: out.path)
        XCTAssertTrue(report.createdManifest)
        let m = try manifest(out)
        XCTAssertEqual(m["format"] as? String, "river-sim-scene")
        XCTAssertEqual((m["version"] as? NSNumber)?.intValue, 1)
        let world = try XCTUnwrap(m["world"] as? [String: Any])
        XCTAssertEqual((world["n"] as? NSNumber)?.intValue, 64)

        let buffers = try XCTUnwrap(m["buffers"] as? [String: [String: Any]])
        let sizes = ["f32": 4, "i32": 4, "u32": 4, "u16": 2, "u8": 1]
        for (name, entry) in buffers {
            XCTAssertEqual(entry["source"] as? String, "sim", name)
            XCTAssertFalse((entry["desc"] as? String ?? "").isEmpty, name)
            XCTAssertFalse((entry["desc"] as? String ?? "").contains("noch nicht beschrieben"), name)
            let file = try XCTUnwrap(entry["file"] as? String)
            XCTAssertEqual(file, "buffers/\(name).bin")
            let shape = try XCTUnwrap(entry["shape"] as? [Int])
            let elem = try XCTUnwrap(sizes[entry["dtype"] as? String ?? ""], name)
            let attrs = try FileManager.default.attributesOfItem(atPath: out.appendingPathComponent(file).path)
            XCTAssertEqual((attrs[.size] as? NSNumber)?.intValue, shape.reduce(1, *) * elem, name)
        }
        // Das Inventar, das die Aufgabe verlangt, plus die nachgerechneten Felder.
        for name in ["h", "rock", "sed", "upliftBase", "rain", "rainWeight", "lithHardness", "lithErodeK",
                     "lithBed", "lithProvince", "temperature", "snow", "ice", "veg", "vegClass", "riparian",
                     "barAge", "hf", "waterLevel", "lakeBalance", "saltCrust", "endorheicInflow",
                     "endorheicBasin", "playaBed", "receiver", "order", "floodParent", "area", "areaMFD",
                     "isChannel", "streamMap", "streamRate", "disturb", "regenPending",
                     "underIce", "flowWeight", "strahler",
                     "meander_cell", "meander_world", "meander_discharge", "meander_width", "meander_bend",
                     "meander_born", "meander_run", "meander_strip_starts",
                     "oxbow_cell", "oxbow_world", "oxbow_strip_starts", "oxbow_age"] {
            XCTAssertNotNil(buffers["sim_\(name)"], name)
        }
        XCTAssertEqual(buffers["sim_h"]?["shape"] as? [Int], [64, 64])
        XCTAssertEqual(buffers["sim_h"]?["dtype"] as? String, "f32")
        XCTAssertEqual(buffers["sim_receiver"]?["dtype"] as? String, "i32")
        XCTAssertEqual(buffers["sim_order"]?["shape"] as? [Int], [64 * 64])

        let sim = try XCTUnwrap(m["sim"] as? [String: Any])
        XCTAssertEqual((sim["seed"] as? NSNumber)?.intValue, 7)
        XCTAssertEqual((sim["year"] as? NSNumber)?.doubleValue, Fixture.terrain.years)
        XCTAssertEqual((sim["n"] as? NSNumber)?.intValue, 64)
        XCTAssertNotNil((sim["config"] as? [String: Any])?["sea"])
        XCTAssertNotNil((sim["height_bands"] as? [String: Any])?["snowStart"])
    }

    func testBufferValuesMatchTheLoadedWorld() throws {
        let out = Fixture.exportDir("values")
        _ = try SimExport.run(worldPath: Fixture.worldPath, exportDir: out.path)
        let t = try WorldSnapshot.read(from: Fixture.worldPath)
        let n = t.cfg.n
        let h = try buffer(out, "sim_h", Float.self)
        let area = try buffer(out, "sim_area", Float.self)
        let barAge = try buffer(out, "sim_barAge", Float.self)
        let receiver = try buffer(out, "sim_receiver", Int32.self)
        let vegClass = try buffer(out, "sim_vegClass", UInt8.self)
        let streamMap = try buffer(out, "sim_streamMap", Float.self)
        let ice = try buffer(out, "sim_ice", Float.self)
        XCTAssertEqual(h.count, n * n)
        // Stichprobe über das ganze Gitter, idx = j*n + i wie im Sim.
        for k in stride(from: 0, to: n * n, by: 97) {
            XCTAssertEqual(h[k], Float(t.h[k]), "h[\(k)]")
            XCTAssertEqual(area[k], Float(t.area[k]), "area[\(k)]")
            XCTAssertEqual(barAge[k], Float(t.barAge[k]), "barAge[\(k)]")
            XCTAssertEqual(receiver[k], t.receiver[k], "receiver[\(k)]")
            XCTAssertEqual(vegClass[k], t.vegClass[k], "vegClass[\(k)]")
            XCTAssertEqual(streamMap[k], Float(t.streamMap[k]), "streamMap[\(k)]")
            XCTAssertEqual(ice[k], Float(t.ice[k]), "ice[\(k)]")
        }
        XCTAssertTrue(t.streamMap.contains { $0 > 0 }, "Fixture ohne Stream-Map prüft nichts")

        // Mäander: Knoten, Strip-Starts und Lauf-Index gegen die Läufe.
        let channels = t.meander.channels
        XCTAssertFalse(channels.isEmpty, "Fixture ohne Mäander-Lauf prüft nichts")
        let cellXZ = try buffer(out, "sim_meander_cell", Float.self)
        let worldXZ = try buffer(out, "sim_meander_world", Float.self)
        let starts = try buffer(out, "sim_meander_strip_starts", UInt32.self)
        let run = try buffer(out, "sim_meander_run", UInt32.self)
        XCTAssertEqual(starts.count, channels.count + 1)
        XCTAssertEqual(Int(starts.last!), channels.reduce(0) { $0 + $1.nodes.count })
        // Weltpunkte nach der Regel, die das Manifest Lesern nennt (`sim.index`).
        let sim = try XCTUnwrap(manifest(out)["sim"] as? [String: Any])
        let origin = try XCTUnwrap(sim["grid_origin"] as? [Double])
        let cell = try XCTUnwrap(sim["cell"] as? Double)
        for (r, ch) in channels.enumerated() {
            XCTAssertEqual(Int(starts[r + 1] - starts[r]), ch.nodes.count)
            let k = Int(starts[r]) + ch.nodes.count / 2
            let p = ch.nodes[ch.nodes.count / 2]
            XCTAssertEqual(cellXZ[2 * k], Float(p.x))
            XCTAssertEqual(cellXZ[2 * k + 1], Float(p.z))
            XCTAssertEqual(Double(worldXZ[2 * k]), origin[0] + p.x * cell, accuracy: 1e-5)
            XCTAssertEqual(Double(worldXZ[2 * k + 1]), origin[1] + p.z * cell, accuracy: 1e-5)
            XCTAssertEqual(run[k], UInt32(r))
        }
    }

    func testForeignManifestEntriesSurviveAndStaleSimEntriesGo() throws {
        let out = Fixture.exportDir("merge")
        try FileManager.default.createDirectory(at: out.appendingPathComponent("buffers"),
                                                withIntermediateDirectories: true)
        let frameEntry: [String: Any] = ["file": "buffers/heights.bin", "dtype": "f32",
                                         "shape": [64, 64], "source": "frame", "desc": "Höhe"]
        let stale: [String: Any] = ["file": "buffers/sim_old.bin", "dtype": "u8",
                                    "shape": [1], "source": "sim", "desc": "alt"]
        try Data([1]).write(to: out.appendingPathComponent("buffers/sim_old.bin"))
        let original: [String: Any] = [
            "format": "river-sim-scene", "version": 1,
            "world": ["seed": 7, "year": Fixture.terrain.years, "n": 64, "world_size": 9.8],
            "camera": ["fov_y_deg": 37.5, "viewport": [3456, 2104]],
            "calibration": ["water": ["water_fresnel": 0.02]],
            "flags": ["ok": true],
            "buffers": ["heights": frameEntry, "sim_old": stale],
        ]
        try JSONSerialization.data(withJSONObject: original)
            .write(to: out.appendingPathComponent("manifest.json"))

        let report = try SimExport.run(worldPath: Fixture.worldPath, exportDir: out.path)
        XCTAssertFalse(report.createdManifest)
        XCTAssertTrue(report.warnings.isEmpty, "\(report.warnings)")
        let m = try manifest(out)
        let buffers = try XCTUnwrap(m["buffers"] as? [String: [String: Any]])
        XCTAssertEqual(NSDictionary(dictionary: buffers["heights"] ?? [:]), NSDictionary(dictionary: frameEntry))
        XCTAssertNil(buffers["sim_old"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: out.appendingPathComponent("buffers/sim_old.bin").path))
        XCTAssertNotNil(buffers["sim_h"])
        for key in ["world", "camera", "calibration", "flags"] {
            XCTAssertEqual(NSDictionary(dictionary: m[key] as? [String: Any] ?? [:]),
                           NSDictionary(dictionary: original[key] as? [String: Any] ?? [:]), key)
        }
        XCTAssertEqual((m["flags"] as? [String: Any])?["ok"] as? Bool, true)
    }

    func testManifestOfAnotherGridIsRejected() throws {
        let out = Fixture.exportDir("othergrid")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let other: [String: Any] = ["format": "river-sim-scene", "version": 1, "world": ["n": 720]]
        try JSONSerialization.data(withJSONObject: other).write(to: out.appendingPathComponent("manifest.json"))
        XCTAssertThrowsError(try SimExport.run(worldPath: Fixture.worldPath, exportDir: out.path)) { error in
            XCTAssertTrue("\(error)".contains("world.n = 720"), "\(error)")
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: out.appendingPathComponent("buffers/sim_h.bin").path))
    }

    func testMissingAndCorruptWorldsFailWithAMessage() throws {
        let out = Fixture.exportDir("bad")
        XCTAssertThrowsError(try SimExport.run(worldPath: Fixture.dir.appendingPathComponent("nope.rsworld").path,
                                               exportDir: out.path)) { error in
            XCTAssertTrue("\(error)".contains("nicht lesbar"), "\(error)")
        }
        // Abgeschnitten: der Sim-Kern meldet die unvollständige Datei.
        let cut = Fixture.dir.appendingPathComponent("cut.rsworld")
        let data = try Data(contentsOf: URL(fileURLWithPath: Fixture.worldPath))
        try data.prefix(data.count / 2).write(to: cut)
        XCTAssertThrowsError(try SimExport.run(worldPath: cut.path, exportDir: out.path)) { error in
            XCTAssertTrue("\(error)".hasPrefix("Spielstand unbrauchbar"), "\(error)")
        }
        // Fremde Datei.
        let junk = Fixture.dir.appendingPathComponent("junk.rsworld")
        try Data("kein Spielstand".utf8).write(to: junk)
        XCTAssertThrowsError(try SimExport.run(worldPath: junk.path, exportDir: out.path)) { error in
            XCTAssertTrue("\(error)".contains("Erkennungsmarke"), "\(error)")
        }
    }

    /// Prozess-Ebene: Exit-Codes und Meldung auf stderr.
    func testExecutableExitCodes() throws {
        let exe = productsDirectory.appendingPathComponent("simexport")
        guard FileManager.default.isExecutableFile(atPath: exe.path) else {
            throw XCTSkip("simexport nicht gebaut unter \(exe.path)")
        }
        func run(_ args: [String]) throws -> (code: Int32, stderr: String) {
            let p = Process()
            p.executableURL = exe
            p.arguments = args
            let err = Pipe()
            p.standardError = err
            p.standardOutput = Pipe()
            try p.run()
            p.waitUntilExit()
            let text = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            return (p.terminationStatus, text)
        }
        let usage = try run([])
        XCTAssertEqual(usage.code, 2)
        XCTAssertTrue(usage.stderr.contains("Aufruf"), usage.stderr)
        let missing = try run([Fixture.dir.appendingPathComponent("nope.rsworld").path,
                               Fixture.exportDir("exe-bad").path])
        XCTAssertEqual(missing.code, 1)
        XCTAssertTrue(missing.stderr.contains("nicht lesbar"), missing.stderr)
        let ok = try run([Fixture.worldPath, Fixture.exportDir("exe-ok").path])
        XCTAssertEqual(ok.code, 0, ok.stderr)
    }

    private var productsDirectory: URL {
        #if os(macOS)
        for bundle in Bundle.allBundles where bundle.bundlePath.hasSuffix(".xctest") {
            return bundle.bundleURL.deletingLastPathComponent()
        }
        return Bundle.main.bundleURL
        #else
        return Bundle.main.bundleURL
        #endif
    }
}
