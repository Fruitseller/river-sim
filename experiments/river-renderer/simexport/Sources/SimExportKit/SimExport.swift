import Foundation
import SimCore

/// Fehler mit deutscher Meldung; `simexport` druckt `description` und endet
/// mit Exit-Code 1.
public enum ExportError: Error, CustomStringConvertible, Equatable {
    case badWorld(String)
    case io(String)
    case manifest(String)

    public var description: String {
        switch self {
        case let .badWorld(m): "Spielstand unbrauchbar: \(m)"
        case let .io(m): m
        case let .manifest(m): "Manifest unbrauchbar: \(m)"
        }
    }
}

/// Ergebnis eines Exports (für Ausgabe und Tests).
public struct ExportReport: Sendable {
    /// Geschriebene Puffer, Name im Manifest → Bytes.
    public var buffers: [(name: String, bytes: Int)] = []
    /// Inventarfelder, die im Spielstand leer sind (Physik aus), mit Grund.
    public var absent: [String: String] = [:]
    /// Hinweise, die den Export nicht verhindern (z. B. anderes Jahr im Manifest).
    public var warnings: [String] = []
    public var manifestPath = ""
    public var createdManifest = false
}

/// Der Export selbst, ohne Prozess-Ebene (die steht in `main.swift`).
public enum SimExport {
    /// Version dieses Werkzeugs im Manifest-Block `sim`. Anheben, wenn sich
    /// Namen, Layout oder Bedeutung eines `sim_*`-Puffers ändern.
    public static let toolVersion = 1
    /// Format des Szenen-Exports, s. `docs/EXPORT_FORMAT.md`.
    public static let sceneFormat = "river-sim-scene"
    public static let sceneVersion = 1

    public static func run(worldPath: String, exportDir: String) throws -> ExportReport {
        let data: Data
        do {
            data = try Data(contentsOf: URL(fileURLWithPath: worldPath))
        } catch {
            throw ExportError.io("Spielstand „\(worldPath)“ nicht lesbar: \(error.localizedDescription)")
        }
        // Volle Prüfung des Spielstands durch den Sim-Kern selbst (Version,
        // Prüfsumme, Config, Inventar, Mäander-Invarianten).
        let terrain: Terrain
        do {
            terrain = try WorldSnapshot.decode(data)
        } catch let e as SnapshotError {
            throw ExportError.badWorld(e.description)
        }
        let raw = try RawWorld(data)
        let cfg = terrain.cfg
        let n = cfg.n

        let dir = URL(fileURLWithPath: exportDir, isDirectory: true)
        let bufDir = dir.appendingPathComponent("buffers", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: bufDir, withIntermediateDirectories: true)
        } catch {
            throw ExportError.io("Export-Ordner „\(bufDir.path)“ nicht anlegbar: \(error.localizedDescription)")
        }

        // Manifest VOR dem Schreiben der Puffer lesen: ein unbrauchbares
        // Manifest bricht ab, bevor irgendetwas im Ordner verändert ist.
        let manifestURL = dir.appendingPathComponent("manifest.json")
        var report = ExportReport()
        report.manifestPath = manifestURL.path
        var manifest = try loadManifest(manifestURL, terrain: terrain, seed: raw.seed, report: &report)

        var entries: [String: Any] = [:]
        var loadedNames: [String] = []
        var derivedNames: [String] = []

        func emit(_ name: String, _ payload: Data, dtype: String, shape: [Int], desc: String) throws {
            let file = "buffers/sim_\(name).bin"
            do {
                try payload.write(to: dir.appendingPathComponent(file), options: .atomic)
            } catch {
                throw ExportError.io("„\(file)“ nicht schreibbar: \(error.localizedDescription)")
            }
            entries["sim_\(name)"] = ["file": file, "dtype": dtype, "shape": shape,
                                      "source": "sim", "desc": desc]
            report.buffers.append((name: "sim_\(name)", bytes: payload.count))
        }

        // 1. Das Inventar, so wie es im Spielstand steht.
        for field in raw.fields {
            let count = field.values.count
            guard count > 0 else {
                report.absent[field.name] = "im Spielstand leer (zugehörige Physik in der Config aus)"
                continue
            }
            let isList = FieldDocs.listFields.contains(field.name)
            guard isList || count == cfg.count else {
                throw ExportError.badWorld("Feld „\(field.name)“ hat \(count) Werte, erwartet \(cfg.count)")
            }
            let shape = isList ? [count] : [n, n]
            let doc = FieldDocs.loaded[field.name] ?? "(in simexport noch nicht beschrieben, s. Terrain.swift)"
            let (payload, dtype, note): (Data, String, String) = switch field.values {
            case let .f64(v): (bytes(v.map(Float.init)), "f32", " [geladen, f64 → f32]")
            case let .i32(v): (bytes(v), "i32", " [geladen]")
            case let .u8(v): (bytes(v), "u8", " [geladen]")
            case let .bool(v): (bytes(v), "u8", " [geladen, Bool als 0/1]")
            }
            try emit(field.name, payload, dtype: dtype, shape: shape, desc: doc + note)
            loadedNames.append(field.name)
        }

        // 2. Nachgerechnet, ohne den Zustand fortzuschreiben (kein `step`).
        if !terrain.ice.isEmpty {
            let mask = terrain.ice.map { UInt8($0 > cfg.iceMinThickness ? 1 : 0) }
            try emit("underIce", bytes(mask), dtype: "u8", shape: [n, n],
                     desc: "Vergletscherungsmaske 1 = ice > iceMinThickness (\(cfg.iceMinThickness)), "
                        + "Gate des fluvialen Abtrags [nachgerechnet aus ice]")
            derivedNames.append("underIce")
        } else {
            report.absent["underIce"] = "kein Eisfeld im Spielstand"
        }
        // `runoffWeight` (Schmelzanteil) steht nicht im Spielstand. `computeRain`
        // auf einer KOPIE der geladenen Welt baut es so, wie der nächste Schritt
        // es zu Beginn sähe; die exportierte Welt bleibt unberührt.
        let copy = try WorldSnapshot.decode(data)
        copy.computeRain()
        if copy.flowWeight.count == cfg.count {
            try emit("flowWeight", bytes(copy.flowWeight.map(Float.init)), dtype: "f32", shape: [n, n],
                     desc: "Abfluss-Gewicht Regen + Schmelzwasser, Landmittel 1, über See 1.0, dimensionslos "
                        + "[nachgerechnet: computeRain auf einer Kopie des geladenen Stands, f64 → f32; "
                        + "das Gewicht, mit dem area im letzten Schritt akkumuliert wurde, lag einen Schritt davor]")
            derivedNames.append("flowWeight")
        } else {
            report.absent["flowWeight"] = "ungewichteter Abfluss (rainWeightedFlow aus)"
        }
        let strahler = terrain.strahlerOrders(minCells: cfg.renderMinCells)
        try emit("strahler", bytes(strahler), dtype: "i32", shape: [n, n],
                 desc: "Strahler-Ordnung des D8-Netzes (Netz = Land mit area ≥ renderMinCells = "
                    + "\(cfg.renderMinCells) Zellen), 0 = kein Netz [nachgerechnet: Terrain.strahlerOrders]")
        derivedNames.append("strahler")

        // 3. Mäander-Zentrumslinien und Altarme.
        let meander = try meanderBuffers(terrain)
        for b in meander {
            try emit(b.name, b.payload, dtype: b.dtype, shape: b.shape, desc: b.desc)
        }

        // 4. Manifest: alte `sim`-Einträge ersetzen, alles andere unverändert.
        var buffers = manifest["buffers"] as? [String: Any] ?? [:]
        for (key, value) in buffers {
            guard let entry = value as? [String: Any], entry["source"] as? String == "sim" else { continue }
            buffers[key] = nil
            if entries[key] == nil, let file = entry["file"] as? String, file.hasPrefix("buffers/sim_") {
                try? FileManager.default.removeItem(at: dir.appendingPathComponent(file))
            }
        }
        for (key, value) in entries { buffers[key] = value }
        manifest["buffers"] = buffers
        manifest["sim"] = try simBlock(terrain: terrain, raw: raw, worldPath: worldPath,
                                       loaded: loadedNames, derived: derivedNames,
                                       meander: meander.map(\.name), absent: report.absent)
        do {
            let json = try JSONSerialization.data(
                withJSONObject: manifest, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            try json.write(to: manifestURL, options: .atomic)
        } catch let e as ExportError {
            throw e
        } catch {
            throw ExportError.io("„\(manifestURL.path)“ nicht schreibbar: \(error.localizedDescription)")
        }
        return report
    }

    // MARK: - Manifest

    /// Vorhandenes Manifest lesen und gegen den Spielstand prüfen, sonst ein
    /// minimales anlegen (`format`/`version`/`world` aus dem Spielstand).
    static func loadManifest(_ url: URL, terrain: Terrain, seed: UInt32,
                             report: inout ExportReport) throws -> [String: Any] {
        let cfg = terrain.cfg
        guard FileManager.default.fileExists(atPath: url.path) else {
            report.createdManifest = true
            return [
                "format": sceneFormat,
                "version": sceneVersion,
                "source": ["tool": "simexport", "created_utc": ISO8601DateFormatter().string(from: Date())],
                "world": [
                    "seed": Int(seed), "year": terrain.years, "n": cfg.n,
                    "world_size": cfg.world, "sea_level": cfg.sea,
                    "height_scale": RenderContract.heightScale,
                    "grid_origin": [-cfg.world / 2, -cfg.world / 2], "cell": cfg.cellSize,
                    "axes": "godot",
                ],
                "buffers": [String: Any](),
            ]
        }
        let object: Any
        do {
            object = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        } catch {
            throw ExportError.manifest("„\(url.path)“ ist kein gültiges JSON: \(error.localizedDescription)")
        }
        guard let m = object as? [String: Any] else {
            throw ExportError.manifest("„\(url.path)“: oberste Ebene ist kein Objekt")
        }
        guard m["format"] as? String == sceneFormat else {
            throw ExportError.manifest("format ist nicht „\(sceneFormat)“")
        }
        guard (m["version"] as? NSNumber)?.intValue == sceneVersion else {
            throw ExportError.manifest("version \(m["version"] ?? "fehlt"), erwartet \(sceneVersion)")
        }
        if let buffers = m["buffers"], !(buffers is [String: Any]) {
            throw ExportError.manifest("buffers ist kein Objekt")
        }
        if let world = m["world"] as? [String: Any] {
            if let mn = (world["n"] as? NSNumber)?.intValue, mn != cfg.n {
                throw ExportError.manifest("world.n = \(mn), der Spielstand hat n = \(cfg.n); "
                                           + "die Puffer passten nicht zum Gitter des Exports")
            }
            if let ms = (world["seed"] as? NSNumber)?.int64Value, ms != Int64(seed) {
                report.warnings.append("world.seed im Manifest ist \(ms), der Spielstand hat \(seed)")
            }
            if let my = (world["year"] as? NSNumber)?.doubleValue, my != terrain.years {
                report.warnings.append("world.year im Manifest ist \(my), der Spielstand steht bei \(terrain.years)")
            }
        }
        return m
    }

    /// Manifest-Block `sim`: Skalare, Höhenbänder, vollständige Config und
    /// welche Puffer geladen bzw. nachgerechnet sind.
    static func simBlock(terrain: Terrain, raw: RawWorld, worldPath: String,
                         loaded: [String], derived: [String], meander: [String],
                         absent: [String: String]) throws -> [String: Any] {
        let cfg = terrain.cfg
        let encoder = JSONEncoder()
        encoder.nonConformingFloatEncodingStrategy =
            .convertToString(positiveInfinity: "inf", negativeInfinity: "-inf", nan: "nan")
        func json<T: Encodable>(_ value: T) throws -> Any {
            try JSONSerialization.jsonObject(with: encoder.encode(value))
        }
        return [
            "tool": "simexport", "tool_version": toolVersion,
            "world_file": URL(fileURLWithPath: worldPath).lastPathComponent,
            "snapshot_version": Int(WorldSnapshot.version),
            "seed": Int(raw.seed), "year": terrain.years,
            "n": cfg.n, "world_size": cfg.world, "cell": cfg.cellSize,
            "grid_origin": [-cfg.world / 2, -cfg.world / 2],
            "sea_level": cfg.sea, "height_scale": RenderContract.heightScale,
            "index": "row-major, idx = j*n + i; Welt x = grid_origin[0] + i*cell, z = grid_origin[1] + j*cell",
            "precision": "Double-Felder als f32 (Render-Zwecke); i32/u8 unverändert",
            "counters": [
                "dropsEmitted": NSNumber(value: raw.dropsEmitted), "dropCarry": raw.dropCarry,
                "beltCouplingCarry": raw.beltCouplingCarry, "flowStepCount": Int(raw.flowStepCount),
                "disturbActive": raw.disturbActive,
            ],
            "height_bands": try json(terrain.heightBands),
            "config": try json(cfg),
            "fields": ["loaded": loaded, "derived": derived, "meander": meander, "absent": absent],
        ]
    }

    // MARK: - Mäander

    struct Buffer {
        let name: String
        let payload: Data
        let dtype: String
        let shape: [Int]
        let desc: String
    }

    /// Zentrumslinien aller Läufe als flache Knotenliste plus Strip-Starts
    /// (Präfix-Offsets, letzter Eintrag = Knotenzahl), dazu die Altarme.
    static func meanderBuffers(_ terrain: Terrain) throws -> [Buffer] {
        let cfg = terrain.cfg, n = cfg.n
        let cell = cfg.cellSize, half = cfg.world / 2
        let h = terrain.h
        func heightAt(_ p: MeanderNode) -> Double { bilinear(h, p.x, p.z, n: n) }

        var cellXZ: [Float] = [], worldXZ: [Float] = []
        var discharge: [Float] = [], width: [Float] = [], born: [Float] = [], bend: [Float] = []
        var run: [UInt32] = [], starts: [UInt32] = [0]
        for (r, ch) in terrain.meander.channels.enumerated() {
            let b = MeanderState.bendStrength(ch, config: cfg, heightAt: heightAt)
            for (i, p) in ch.nodes.enumerated() {
                cellXZ += [Float(p.x), Float(p.z)]
                worldXZ += [Float(p.x * cell - half), Float(p.z * cell - half)]
                discharge.append(Float(ch.discharge[i]))
                width.append(Float(MeanderState.beltWidthCells(discharge: ch.discharge[i], config: cfg)))
                born.append(Float(ch.bornAt(i)))
                bend.append(Float(b[i]))
                run.append(UInt32(r))
            }
            starts.append(UInt32(cellXZ.count / 2))
        }
        let nodes = run.count, runs = starts.count - 1

        var oxCell: [Float] = [], oxWorld: [Float] = [], oxStarts: [UInt32] = [0]
        for ox in terrain.meander.oxbows {
            for p in ox {
                oxCell += [Float(p.x), Float(p.z)]
                oxWorld += [Float(p.x * cell - half), Float(p.z * cell - half)]
            }
            oxStarts.append(UInt32(oxCell.count / 2))
        }
        let oxNodes = oxCell.count / 2, oxCount = oxStarts.count - 1
        let lines = "Knoten aller Läufe hintereinander, Lauf r = Knoten [strip_starts[r], strip_starts[r+1])"
        return [
            Buffer(name: "meander_cell", payload: bytes(cellXZ), dtype: "f32", shape: [nodes, 2],
                   desc: "Mäander-Zentrumslinien, Knoten (x = Spalte i, z = Zeile j) in kontinuierlichen "
                    + "Zellkoordinaten; \(lines) [geladen]"),
            Buffer(name: "meander_world", payload: bytes(worldXZ), dtype: "f32", shape: [nodes, 2],
                   desc: "dieselben Knoten in Godot-Weltkoordinaten (x, z) = grid_origin + (i, j)·cell [geladen]"),
            Buffer(name: "meander_discharge", payload: bytes(discharge), dtype: "f32", shape: [nodes],
                   desc: "Abfluss je Knoten in Zellflächen-Einheiten (∝ Abfluss, vergleichbar mit area / cell²) [geladen]"),
            Buffer(name: "meander_width", payload: bytes(width), dtype: "f32", shape: [nodes],
                   desc: "Kanalbreite in Zellen aus dem Abfluss (MeanderState.beltWidthCells, dieselbe Kurve "
                    + "wie die Band-Geometrie); × cell = Welteinheiten [nachgerechnet]"),
            Buffer(name: "meander_bend", payload: bytes(bend), dtype: "f32", shape: [nodes],
                   desc: "signierte Bogenstärke −1…+1 (+ = Linksbogen, Außenseite rechts der Fließrichtung), "
                    + "× Mobilität; Kolk zur Außenkurve (MeanderState.bendStrength, Höhe bilinear aus h) [nachgerechnet]"),
            Buffer(name: "meander_born", payload: bytes(born), dtype: "f32", shape: [nodes],
                   desc: "Geburtsjahr je Knoten (Sim-Jahr), −inf = schon immer da; NICHT im Spielstand, "
                    + "nach dem Laden deshalb überall −inf [geladen = Ladezustand]"),
            Buffer(name: "meander_run", payload: bytes(run), dtype: "u32", shape: [nodes],
                   desc: "Lauf-Index je Knoten (0 … \(max(0, runs - 1))), Reihenfolge wie meander.channels"),
            Buffer(name: "meander_strip_starts", payload: bytes(starts), dtype: "u32", shape: [runs + 1],
                   desc: "erster Knoten je Lauf, letzter Eintrag = Knotenzahl (\(runs) Läufe); Knoten laufen Quelle → Mündung"),
            Buffer(name: "oxbow_cell", payload: bytes(oxCell), dtype: "f32", shape: [oxNodes, 2],
                   desc: "Altarme, Knoten (x = i, z = j) in Zellkoordinaten; Altarm a = Knoten "
                    + "[oxbow_strip_starts[a], oxbow_strip_starts[a+1]) [geladen]"),
            Buffer(name: "oxbow_world", payload: bytes(oxWorld), dtype: "f32", shape: [oxNodes, 2],
                   desc: "Altarm-Knoten in Godot-Weltkoordinaten (x, z) [geladen]"),
            Buffer(name: "oxbow_strip_starts", payload: bytes(oxStarts), dtype: "u32", shape: [oxCount + 1],
                   desc: "erster Knoten je Altarm, letzter Eintrag = Knotenzahl (\(oxCount) Altarme)"),
            Buffer(name: "oxbow_age", payload: bytes(terrain.meander.oxbowAge.map(Float.init)), dtype: "f32",
                   shape: [terrain.meander.oxbowAge.count],
                   desc: "Alter je Altarm in Sim-Jahren seit dem Abschnüren [geladen]"),
        ]
    }

    /// Bilineare Abtastung eines n×n-Felds in Zellkoordinaten, am Rand geklemmt.
    static func bilinear(_ f: [Double], _ x: Double, _ z: Double, n: Int) -> Double {
        let xc = min(max(x, 0), Double(n - 1)), zc = min(max(z, 0), Double(n - 1))
        let i0 = min(Int(xc), n - 2), j0 = min(Int(zc), n - 2)
        let fx = xc - Double(i0), fz = zc - Double(j0)
        let a = f[j0 * n + i0], b = f[j0 * n + i0 + 1]
        let c = f[(j0 + 1) * n + i0], d = f[(j0 + 1) * n + i0 + 1]
        return (a * (1 - fx) + b * fx) * (1 - fz) + (c * (1 - fx) + d * fx) * fz
    }
}

/// Rohbytes eines Zahlen-Arrays (Host ist Little-Endian, s. `RawWorld`).
func bytes<T>(_ values: [T]) -> Data {
    values.withUnsafeBufferPointer { Data(buffer: $0) }
}
