import Foundation

/// **Welt-Speicherformat** (Issue #8). Schreibt und liest den vollständigen
/// Sim-Zustand (`TerrainState`, Inventar in `Terrain.swift`) plus Seed und
/// Config in EINE versionierte Datei.
///
/// ## Warum ein eigenes Binärformat
///
/// Der Zustand besteht aus ~30 Feldern à n² `Double` (n = 832 → 692 224 Zellen,
/// 5,5 MB je Feld; eine Welt ≈ 120 MB, gemessen 182 Byte/Zelle — vor den
/// Kryo-Feldern aus Issue #33 waren es 109 MB / 166 Byte). Zwei harte
/// Anforderungen bestimmen die Kodierung:
///
/// 1. **Bit-Genauigkeit.** Die Abnahme-Invariante ist Determinismus: ein
///    geladener Zustand muss bit-identisch weiterlaufen. Ein einzelnes
///    verlorenes ULP divergiert über das chaotische System messbar (dieselbe
///    Erfahrung wie bei `powFast`). Gespeichert wird deshalb das
///    IEEE-754-Bitmuster jedes `Double`, nicht seine Dezimaldarstellung.
/// 2. **Größe/Zeit.** JSON braucht für dieselben Zahlen ~3× so viele Bytes und
///    einen Parser je Zahl (120 MB → ~380 MB Text). Plist-XML
///    genauso. Binäres Plist wäre bit-genau, verpackt aber jedes Element als
///    eigenes Objekt — für 17 Mio. Zahlen unbrauchbar.
///
/// Deshalb: roher Block-Transfer der Zahlenfelder (`memcpy`-Tempo,
/// Little-Endian) in einem selbstbeschreibenden Container. Die **Config** ist
/// dagegen klein und ändert ihre Felder häufig — sie liegt als **binäres Plist**
/// (Codable-synthetisiert, `Double` exakt als 8 Byte) im Container. So muss
/// niemand beim Hinzufügen einer Stellschraube in `Config.swift` daran denken,
/// den Serialisierer nachzuziehen; eine fehlende Stellschraube in einer alten
/// Datei ist ein harter Dekodier-Fehler statt eines stillen Default-Werts.
///
/// ## Aufbau
///
/// ```text
/// Kopf (28 Byte, ungeprüft lesbar — für die Versionsprüfung ohne Vollladen):
///   [0..8)   Magic "RIVERSIM" (ASCII)
///   [8..12)  u32 Formatversion
///   [12..20) u64 Länge der Nutzdaten
///   [20..28) u64 FNV-1a-64 der Nutzdaten
/// Nutzdaten:
///   u32 Länge + Bytes  binäres Plist der SimConfig
///   u32 seed · f64 years · u64 dropsEmitted · f64 dropCarry
///   f64 beltCouplingCarry · u32 flowStepCount · u8 disturbActive
///   8 × f64            Höhenbänder (Issue #4)
///   u32 Feldzahl, je Feld:
///     u32 Länge + Name (ASCII) · u8 Typ (0 f64 · 1 i32 · 2 u8 · 3 bool)
///     u8 Kodierung (0 roh · 1 konstant) · u32 Elementzahl · Nutzdaten
///   u32 Kanalzahl, je Kanal: u32 Knotenzahl · Knoten (f64 x, f64 z) · f64 Abfluss
///   u32 Altarmzahl, je Altarm: u32 Knotenzahl · Knoten; danach f64 Alter je Altarm
/// ```
///
/// Der Kopf trägt Länge UND Prüfsumme der Nutzdaten: eine abgebrochene
/// Speicherung (Absturz, volle Platte) fällt beim Laden auf, statt als Welt mit
/// Müll-Feldern durchzugehen. Die **Version wird VOR der Prüfsumme geprüft**,
/// damit eine Datei aus einer älteren Version die Meldung „falsche Version"
/// bekommt und nicht „defekt".
///
/// Feldnamen reisen mit: Umbenennen/Umsortieren im Inventar ist damit ein
/// erkennbarer Fehler und kein stiller Feldversatz.
///
/// ## Config-Abweichung (Abnahmepunkt 4)
///
/// Die Datei-Config ist **autoritativ** — eine geladene Welt läuft mit exakt der
/// Config, mit der sie gespeichert wurde, auch wenn der Programm-Default sich
/// seither geändert hat. Begründung: Feldlängen (`n`), Kalibrierung und
/// Bit-Determinismus hängen zusammen; ein Mischen aus Datei- und
/// Programm-Config wäre eine dritte, nirgends getestete Konfiguration. Wer eine
/// alte Welt mit neuer Physik weiterlaufen lassen will, braucht dafür eine
/// bewusste Migration, keinen stillen Merge. Folge: Änderungen an
/// `SimConfig()`-Defaults wirken nur auf NEUE Welten.
public enum WorldSnapshot {
    /// Erkennungsmarke am Dateianfang.
    public static let magic: [UInt8] = Array("RIVERSIM".utf8)

    /// **Formatversion.** Bei jeder Änderung an Inventar, Reihenfolge oder
    /// Kodierung um 1 erhöhen — alte Dateien werden dann abgelehnt (es gibt
    /// bewusst keine Aufwärts-Migration, s. Typ-Doku).
    /// Version 3 (Issue #33): die Kryo-Felder `temperature`, `snow` und `ice`
    /// kommen GEMEINSAM hinein — auch `ice`, das erst Issue #35 beschreibt. Weil
    /// es keine Migration gibt, wäre jeder weitere Sprung eine zweite Runde
    /// ungültiger Spielstände; das vollständige Inventar der Klima-Vertikalen
    /// steht deshalb in `docs/research-climate-cryosphere.md` §6 und ist mit
    /// diesem Sprung abgeschlossen.
    /// Version 4 (Issue #108): die vier neuen Stellschrauben der Kanal-Hebel
    /// (`channelFlowMinCells`/`FullCells`, `channelDiffusionDamp`,
    /// `flowDepositDamp`, `puddleFillSkipsFlowCells`) reisen über die
    /// synthetisierte Config-Kodierung mit. Eine Version-3-Datei hat die Schlüssel
    /// nicht und ist damit ohnehin nicht mehr dekodierbar — der Sprung sorgt nur
    /// dafür, dass der Nutzer die klare Versions-Meldung sieht statt eines
    /// Plist-Fehlers.
    /// Version 5 (Issue #174): die Großform-Stellschraube `rangeLandform`
    /// reist über die synthetisierte Config-Kodierung mit — eine Version-4-Datei
    /// hat den Schlüssel nicht (Begründung wie bei Version 4).
    /// Version 6 (Issue #174, Paket B): Feld `barAge` (Alter der
    /// Gleithang-Bänke) und die Stellschrauben des Mäandergürtels.
    /// Version 7 (Issue #187): die Stellschrauben der Kopplung Gürtel ↔
    /// Entwässerung (`meanderBeltCoupling` …) reisen über die synthetisierte
    /// Config-Kodierung mit (Begründung wie bei Version 4).
    /// Version 8 (Issue #174): die Gleichgewichtslinien-Temperatur des Eises
    /// (`iceFirnTemp`) reist über die synthetisierte Config-Kodierung mit
    /// (Begründung wie bei Version 4).
    /// Version 9 (Issue #174, Delta): die Stellschrauben der Delta-Schüttung
    /// (`deltaTrapFraction` ff.) reisen über die Config-Kodierung mit — eine
    /// Version-8-Datei hat die Schlüssel nicht (Begründung wie bei Version 4).
    /// Version 10 (Issue #174): Restzeit des festen Gürtel-Kopplungstakts und
    /// Config-Schalter für die geteilte Profil-Relaxation.
    /// Version 11 (Issue #174, Gletscher): die Stellschrauben des Lawinen-Abgangs
    /// des Firns (`iceAvalancheSlopeLo` ff.) reisen über die Config-Kodierung mit
    /// (Begründung wie bei Version 4).
    /// Version 12 (Issue #187): die Stellschraube der Schwellen-Kappung im
    /// Gürtelbett (`meanderBeltSillCutDepths`) reist über die synthetisierte
    /// Config-Kodierung mit — eine Version-11-Datei hat den Schlüssel nicht
    /// (Begründung wie bei Version 4).
    /// OHNE Sprung (Issue #251): `floodplainEnabled` und die sechs
    /// `floodplain*`-Parameter sind aus der Config entfernt. Eine ältere
    /// Version-12-Datei trägt die Schlüssel noch; die synthetisierte
    /// Dekodierung ignoriert unbekannte Schlüssel, die Datei lädt also
    /// weiter (Wächter
    /// `WorldSnapshotTests.testConfigWithRemovedFloodplainKeysStillDecodes`).
    /// Ein Sprung hätte genau diese Dateien grundlos abgelehnt. Bewusster
    /// Kompromiss in der Gegenrichtung: eine Datei dieses Builds trägt
    /// ebenfalls Version 12, aber keine `floodplain*`-Schlüssel; ein Build
    /// von vor #251 besteht die Versionsprüfung und scheitert erst beim
    /// Dekodieren (`configDecodingFailed` statt der klaren Versionsmeldung).
    /// Für eine lokale Einzelnutzer-App vertretbar.
    public static let version: UInt32 = 12

    /// Übliche Dateiendung („river-sim world").
    public static let fileExtension = "rsworld"

    private static let headerLength = 28

    /// Little-Endian ist Teil des Formats: die Zahlenfelder werden als Block
    /// kopiert (bei 17 Mio. Werten ist elementweises Byte-Swapping kein
    /// Nebeneffekt mehr, sondern die Laufzeit). Alle Zielplattformen (x86_64,
    /// arm64) sind LE; auf einer Big-Endian-Maschine bricht der Zugriff
    /// kontrolliert ab, statt Müll zu schreiben.
    private static var hostIsLittleEndian: Bool { UInt32(1).littleEndian == 1 }

    // MARK: - Datei-Ebene

    /// Schreibt die Welt **atomar** nach `path` (Foundation legt eine temporäre
    /// Datei daneben und ersetzt das Ziel per `rename`): ein Absturz mitten im
    /// Schreiben lässt den vorherigen Spielstand intakt, statt ihn zu
    /// halbieren. Fehlende Ordner werden angelegt. Rückgabe: Dateigröße in Byte.
    @discardableResult
    public static func write(_ terrain: Terrain, to path: String) throws -> Int {
        let data = try encode(terrain)
        let url = URL(fileURLWithPath: path)
        let dir = url.deletingLastPathComponent()
        if !dir.path.isEmpty {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        do {
            try data.write(to: url, options: .atomic)
        } catch {
            throw SnapshotError.writeFailed(path: path, reason: error.localizedDescription)
        }
        return data.count
    }

    /// Lädt eine Welt aus `path`. Wirft `SnapshotError` mit deutscher
    /// Beschreibung — insbesondere `unsupportedVersion` für Dateien aus einer
    /// anderen Formatversion.
    public static func read(from path: String) throws -> Terrain {
        let data: Data
        do {
            data = try Data(contentsOf: URL(fileURLWithPath: path))
        } catch {
            throw SnapshotError.readFailed(path: path, reason: error.localizedDescription)
        }
        return try decode(data)
    }

    /// Liest NUR den Kopf (28 Byte) und gibt die Formatversion zurück — für eine
    /// Vorprüfung, ohne über 100 MB zu laden.
    public static func peekVersion(at path: String) throws -> UInt32 {
        guard let handle = FileHandle(forReadingAtPath: path) else {
            throw SnapshotError.readFailed(path: path, reason: "Datei nicht lesbar")
        }
        defer { try? handle.close() }
        let head = handle.readData(ofLength: headerLength)
        var reader = ByteReader(head)
        return try readHeader(&reader).version
    }

    /// Liest Kopf + Config-Block, aber KEINE Felder. Damit kann ein Frontend vor
    /// dem Laden entscheiden, ob es diese Welt darstellen kann (die
    /// Render-Pipeline steht je Sitzung auf einem festen `n`).
    public static func peekConfig(at path: String) throws -> SimConfig {
        guard let handle = FileHandle(forReadingAtPath: path) else {
            throw SnapshotError.readFailed(path: path, reason: "Datei nicht lesbar")
        }
        defer { try? handle.close() }
        var head = ByteReader(handle.readData(ofLength: headerLength + 4))
        let header = try readHeader(&head)
        let rawLength = try head.u32()
        // Schutz vor korrupten oder riesigen Config-Längen: die Config ist Teil der
        // Nutzdaten (u32 Länge + Bytes), kann also zusammen mit den 4 Längenbytes
        // nicht größer sein als die im Kopf deklarierte Nutzdatenlänge.
        guard let length = Int(exactly: rawLength),
              UInt64(length) + 4 <= header.payloadLength else {
            let maxSafe = UInt64(Int.max) - UInt64(headerLength + 4)
            let exp = headerLength + 4 + Int(min(UInt64(rawLength), maxSafe))
            let found = headerLength + Int(min(header.payloadLength, UInt64(Int.max) - UInt64(headerLength)))
            throw SnapshotError.truncated(expected: exp, found: found)
        }
        let blob = handle.readData(ofLength: length)
        guard blob.count == length else {
            throw SnapshotError.truncated(expected: headerLength + 4 + length,
                                          found: headerLength + 4 + blob.count)
        }
        do {
            return try PropertyListDecoder().decode(SimConfig.self, from: blob)
        } catch {
            throw SnapshotError.configDecodingFailed(reason: "\(error)")
        }
    }

    // MARK: - Kodieren

    public static func encode(_ terrain: Terrain) throws -> Data {
        guard hostIsLittleEndian else { throw SnapshotError.unsupportedHostByteOrder }
        let state = terrain.state
        var body = ByteWriter()

        let configData: Data
        do {
            let encoder = PropertyListEncoder()
            encoder.outputFormat = .binary
            configData = try encoder.encode(terrain.cfg)
        } catch {
            throw SnapshotError.configEncodingFailed(reason: error.localizedDescription)
        }
        body.blob(configData)

        body.u32(state.seed)
        body.f64(state.years)
        body.u64(state.dropsEmitted)
        body.f64(state.dropCarry)
        body.f64(state.beltCouplingCarry)
        body.u32(state.flowStepCount)
        body.u8(state.disturbActive ? 1 : 0)

        let b = state.heightBands
        for v in [b.vegFull, b.vegRamp, b.rockStart, b.rockFull,
                  b.snowStart, b.snowFull, b.coniferLow, b.coniferHigh] { body.f64(v) }

        body.u32(UInt32(doubleFields.count + int32Fields.count
                        + uint8Fields.count + boolFields.count))
        for f in doubleFields { body.field(f.name, kind: .f64, values: state[keyPath: f.path]) }
        for f in int32Fields { body.field(f.name, kind: .i32, values: state[keyPath: f.path]) }
        for f in uint8Fields { body.field(f.name, kind: .u8, values: state[keyPath: f.path]) }
        for f in boolFields {
            body.field(f.name, kind: .bool,
                       values: state[keyPath: f.path].map { $0 ? UInt8(1) : UInt8(0) })
        }

        body.u32(UInt32(state.meanderChannels.count))
        for ch in state.meanderChannels {
            body.u32(UInt32(ch.nodes.count))
            for node in ch.nodes { body.f64(node.x); body.f64(node.z) }
            body.doubles(ch.discharge)
        }
        body.u32(UInt32(state.oxbows.count))
        for ox in state.oxbows {
            body.u32(UInt32(ox.count))
            for node in ox { body.f64(node.x); body.f64(node.z) }
        }
        body.doubles(state.oxbowAge)

        var out = ByteWriter()
        out.bytes(magic)
        out.u32(version)
        out.u64(UInt64(body.data.count))
        out.u64(fnv1a64(body.data))
        out.data.append(body.data)
        return out.data
    }

    // MARK: - Dekodieren

    public static func decode(_ data: Data) throws -> Terrain {
        guard hostIsLittleEndian else { throw SnapshotError.unsupportedHostByteOrder }
        var reader = ByteReader(data)
        let header = try readHeader(&reader)
        // Defensiv gegen Überlauf (UInt64.max etc.): eine ungültige oder überlange
        // Nutzdatenlänge wirft sauber `truncated`, statt bei Int(...) zu trappen.
        guard let payloadLength = Int(exactly: header.payloadLength),
              reader.remaining >= payloadLength else {
            let maxSafe = UInt64(Int.max) - UInt64(headerLength)
            let exp = headerLength + Int(min(header.payloadLength, maxSafe))
            throw SnapshotError.truncated(expected: exp, found: data.count)
        }
        let payload = try reader.take(payloadLength)
        let sum = fnv1a64(payload)
        guard sum == header.checksum else {
            throw SnapshotError.checksumMismatch(expected: header.checksum, found: sum)
        }

        var body = ByteReader(payload)
        let configData = try body.blob()
        let config: SimConfig
        do {
            config = try PropertyListDecoder().decode(SimConfig.self, from: configData)
        } catch {
            throw SnapshotError.configDecodingFailed(reason: "\(error)")
        }
        if let violation = config.gridViolation {
            throw SnapshotError.invalidState(reason: violation)
        }
        let count = config.count

        var state = TerrainState()
        state.seed = try body.u32()
        state.years = try body.f64()
        state.dropsEmitted = try body.u64()
        state.dropCarry = try body.f64()
        state.beltCouplingCarry = try body.f64()
        state.flowStepCount = try body.u32()
        state.disturbActive = try body.u8() != 0
        state.heightBands = HeightBands(vegFull: try body.f64(), vegRamp: try body.f64(),
                                       rockStart: try body.f64(), rockFull: try body.f64(),
                                       snowStart: try body.f64(), snowFull: try body.f64(),
                                       coniferLow: try body.f64(), coniferHigh: try body.f64())

        let fieldCount = Int(try body.u32())
        let expectedFields = doubleFields.count + int32Fields.count
            + uint8Fields.count + boolFields.count
        guard fieldCount == expectedFields else {
            throw SnapshotError.fieldCountMismatch(expected: expectedFields, found: fieldCount)
        }
        for f in doubleFields {
            state[keyPath: f.path] = try body.field(f, kind: .f64, count: count) {
                try $0.doubles($1)
            }
        }
        for f in int32Fields {
            state[keyPath: f.path] = try body.field(f, kind: .i32, count: count) {
                try $0.int32s($1)
            }
        }
        for f in uint8Fields {
            state[keyPath: f.path] = try body.field(f, kind: .u8, count: count) {
                try $0.uint8s($1)
            }
        }
        for f in boolFields {
            let raw = try body.field(f, kind: .bool, count: count) { try $0.uint8s($1) }
            state[keyPath: f.path] = raw.map { $0 != 0 }
        }

        // `reserveCapacity` NIE direkt mit einer Zahl aus der Datei: eine
        // gefälschte Knotenzahl würde Gigabytes anfordern, bevor der
        // Längen-Check der Leseoperationen greift. Obergrenze ist, was im Rest
        // der Datei überhaupt stehen kann.
        let channelCount = Int(try body.u32())
        var channels: [RiverChannel] = []
        channels.reserveCapacity(min(channelCount, body.remaining / 4))
        for _ in 0..<channelCount {
            let nodeCount = Int(try body.u32())
            var nodes: [MeanderNode] = []
            nodes.reserveCapacity(min(nodeCount, body.remaining / 24)) // x, z, Abfluss
            for _ in 0..<nodeCount {
                nodes.append(MeanderNode(x: try body.f64(), z: try body.f64()))
            }
            let discharge = try body.doubles(nodeCount)
            try validateChannel(index: channels.count, nodes: nodes, discharge: discharge,
                                n: config.n)
            channels.append(RiverChannel(nodes: nodes, discharge: discharge))
        }
        state.meanderChannels = channels

        let oxbowCount = Int(try body.u32())
        var oxbows: [[MeanderNode]] = []
        oxbows.reserveCapacity(min(oxbowCount, body.remaining / 4))
        for _ in 0..<oxbowCount {
            let nodeCount = Int(try body.u32())
            var nodes: [MeanderNode] = []
            nodes.reserveCapacity(min(nodeCount, body.remaining / 16)) // x, z
            for _ in 0..<nodeCount {
                nodes.append(MeanderNode(x: try body.f64(), z: try body.f64()))
            }
            try validateChannel(index: oxbows.count, nodes: nodes, discharge: [], n: config.n,
                                kind: "Altarm")
            oxbows.append(nodes)
        }
        state.oxbows = oxbows
        state.oxbowAge = try body.doubles(oxbowCount)

        guard body.remaining == 0 else {
            throw SnapshotError.trailingBytes(count: body.remaining)
        }
        try validateValues(state)

        let terrain = Terrain(allocating: config, seed: state.seed)
        terrain.restore(state)
        return terrain
    }

    /// Lauf-Invariante (Issue #270): jeder Knoten endlich und so nah am
    /// Gitter, dass er auf eine Gitterzelle rundet, also in (−0,5, n − 0,5);
    /// jeder Abfluss endlich. Nicht exakt [0, n − 1]: migrierende Läufe klemmt
    /// die Sim dorthin (`RiverChannel.clampToWorld`), Läufe ohne Migration aus
    /// `meander.resampled` aber nicht, und deren Endknoten kann um ein ulp
    /// hinter dem Gitterrand liegen (Review zu #325). Der Band-Bau rundet und
    /// klemmt jeden Index ohnehin; abgelehnt wird, was nicht mehr auf eine
    /// Zelle rundet (kaputte Datei). Dass Knoten- und
    /// Abflusszahl gleich sind, folgt schon aus dem Format (eine Zahl für
    /// beide). Eine Datei, die das verletzt, ist kaputt und wird abgelehnt,
    /// statt im Band-Bau still Flüsse zu verlieren.
    private static func validateChannel(index: Int, nodes: [MeanderNode],
                                        discharge: [Double], n: Int,
                                        kind: String = "Mäander-Lauf") throws {
        let lo = -0.5, hi = Double(n) - 0.5
        for (k, node) in nodes.enumerated() {
            let inGrid = { (v: Double) in v.isFinite && v > lo && v < hi }
            guard inGrid(node.x), inGrid(node.z) else {
                throw SnapshotError.invalidState(
                    reason: "\(kind) \(index), Knoten \(k) liegt bei (\(node.x), \(node.z)), "
                        + "außerhalb des Gitters (\(lo), \(hi))")
            }
        }
        if let k = discharge.firstIndex(where: { !$0.isFinite }) {
            throw SnapshotError.invalidState(
                reason: "Mäander-Lauf \(index), Knoten \(k): Abfluss \(discharge[k]) ist nicht endlich")
        }
    }

    /// Felder in Einheiten der Sim-Höhe.
    private static let heightFields: Set<String> = [
        "h", "rock", "sed", "upliftBase", "hf", "waterLevel", "lakeBalance", "snow", "ice",
    ]

    /// Werte, mit denen ein Pass rechnen kann. Eine Datei mit gültiger Prüfsumme,
    /// aber `h = 1e300` oder unendlichem Eis beendete sonst den PROZESS (Trap bei
    /// `Int(…)` in den Pässen), und ein Zellindex außerhalb des Gitters läse
    /// fremden Speicher. Bewusst weit: Höhen liegen bei −0,3 … 1,4, erlaubt ist
    /// ±100; alles Übrige (Abfluss, Alter, Jahre) darf bis 1e12.
    private static func validateValues(_ s: TerrainState) throws {
        func check(_ name: String, _ values: [Double], _ range: ClosedRange<Double>) throws {
            // `contains` ist für NaN falsch, eine Prüfung fängt also alles.
            guard let k = values.firstIndex(where: { !range.contains($0) }) else { return }
            throw SnapshotError.invalidState(
                reason: "Feld „\(name)“, Eintrag \(k): \(values[k]) ist kein möglicher Wert")
        }
        let anything = -1e12...1e12
        for f in doubleFields {
            try check(f.name, s[keyPath: f.path],
                      heightFields.contains(f.name) ? -100...100 : anything)
        }
        for ch in s.meanderChannels { try check("Abfluss der Läufe", ch.discharge, anything) }
        try check("Alter der Altarme", s.oxbowAge, anything)
        try check("Jahr", [s.years], 0...1e12)
        // Beide Überträge treiben im nächsten Schritt Schleifen: `dropCarry` ist ein
        // angebrochener Tropfen, der Kopplungstakt höchstens Takt plus ein Schritt.
        try check("Tropfen-Übertrag", [s.dropCarry], 0...1)
        try check("Kopplungstakt", [s.beltCouplingCarry], 0...1e6)
        let b = s.heightBands
        try check("Höhenbänder", [b.vegFull, b.vegRamp, b.rockStart, b.rockFull, b.snowStart,
                                  b.snowFull, b.coniferLow, b.coniferHigh], anything)

        let cells = Int32(s.h.count)
        for f in int32Fields {
            // −1 = kein Empfänger; `order` zählt jede Zelle auf, dort gibt es das nicht.
            let lowest: Int32 = f.name == "order" ? 0 : -1
            let values = s[keyPath: f.path]
            if let k = values.firstIndex(where: { $0 < lowest || $0 >= cells }) {
                throw SnapshotError.invalidState(
                    reason: "Feld „\(f.name)“, Eintrag \(k): Zelle \(values[k]) gibt es nicht")
            }
        }
        // Indiziert die Faktoren je Klasse (`Terrain.vegTypeFactors`).
        if let k = s.vegClass.firstIndex(where: { $0 >= Terrain.vegClassCount }) {
            throw SnapshotError.invalidState(
                reason: "Feld „vegClass“, Eintrag \(k): Klasse \(s.vegClass[k]) gibt es nicht")
        }
    }

    private struct Header {
        let version: UInt32
        let payloadLength: UInt64
        let checksum: UInt64
    }

    private static func readHeader(_ reader: inout ByteReader) throws -> Header {
        // Erst die Marke, dann die Länge: eine fremde (womöglich winzige) Datei
        // soll „keine river-sim-Welt" heißen und nicht „unvollständig".
        guard reader.remaining >= magic.count else { throw SnapshotError.badMagic }
        let mark = try reader.take(magic.count)
        guard Array(mark) == magic else { throw SnapshotError.badMagic }
        guard reader.remaining >= headerLength - magic.count else {
            throw SnapshotError.truncated(expected: headerLength,
                                          found: magic.count + reader.remaining)
        }
        // Version VOR Prüfsumme: eine Datei aus einer anderen Version soll als
        // solche gemeldet werden, nicht als „defekt".
        let fileVersion = try reader.u32()
        guard fileVersion == version else {
            throw SnapshotError.unsupportedVersion(found: fileVersion, expected: version)
        }
        return Header(version: fileVersion,
                      payloadLength: try reader.u64(),
                      checksum: try reader.u64())
    }

    // MARK: - Feld-Inventar (Reihenfolge = Dateireihenfolge)

    /// Ein Feld des Inventars. `mayBeEmpty` gilt für die Felder, die
    /// abschaltbare Physik führt (leeres Array = Schalter aus) — bei allen
    /// anderen ist eine andere Länge als `cfg.count` ein Fehler.
    struct FieldSpec<T> {
        let name: String
        let path: WritableKeyPath<TerrainState, [T]>
        let mayBeEmpty: Bool
        init(_ name: String, _ path: WritableKeyPath<TerrainState, [T]>,
             mayBeEmpty: Bool = false) {
            self.name = name
            self.path = path
            self.mayBeEmpty = mayBeEmpty
        }
    }

    /// Die Tests iterieren diese Tabellen (statt eine zweite Feldliste zu
    /// führen): ein neues Feld im Inventar wird damit automatisch mitgeprüft.
    ///
    /// Swift 6 (Issue #201): `nonisolated(unsafe)`, weil `WritableKeyPath`
    /// (objc-Klasse) nicht `Sendable` ist und `FieldSpec` ihn führt. Die
    /// Tabellen sind unveränderliche `let`-Werte (String, KeyPath, Bool —
    /// nichts davon wird hier angewendet, gelesen oder verändert); die
    /// Markierung betrifft nur die globale Konstante, nicht die Nutzung.
    nonisolated(unsafe) static let doubleFields: [FieldSpec<Double>] = [
        .init("h", \.h), .init("rock", \.rock), .init("sed", \.sed),
        .init("upliftBase", \.upliftBase), .init("rain", \.rain),
        .init("rainWeight", \.rainWeight, mayBeEmpty: true),
        .init("lithHardness", \.lithHardness, mayBeEmpty: true),
        .init("lithErodeK", \.lithErodeK, mayBeEmpty: true),
        .init("lithBed", \.lithBed, mayBeEmpty: true),
        .init("lithProvince", \.lithProvince, mayBeEmpty: true),
        // Klima-Vertikale (Issue #33) — leer, wenn cfg.climateEnabled aus ist.
        .init("temperature", \.temperature, mayBeEmpty: true),
        .init("snow", \.snow, mayBeEmpty: true),
        .init("ice", \.ice, mayBeEmpty: true),
        .init("veg", \.veg), .init("riparian", \.riparian),
        .init("barAge", \.barAge),
        .init("hf", \.hf), .init("waterLevel", \.waterLevel),
        .init("lakeBalance", \.lakeBalance), .init("saltCrust", \.saltCrust),
        .init("endorheicInflow", \.endorheicInflow),
        .init("area", \.area), .init("areaMFD", \.areaMFD),
        .init("streamMap", \.streamMap), .init("streamRate", \.streamRate),
        .init("disturb", \.disturb), .init("regenPending", \.regenPending),
    ]
    nonisolated(unsafe) static let int32Fields: [FieldSpec<Int32>] = [
        .init("receiver", \.receiver), .init("order", \.order),
        .init("floodParent", \.floodParent),
    ]
    nonisolated(unsafe) static let uint8Fields: [FieldSpec<UInt8>] = [
        .init("vegClass", \.vegClass), .init("endorheicBasin", \.endorheicBasin),
    ]
    nonisolated(unsafe) static let boolFields: [FieldSpec<Bool>] = [
        .init("isChannel", \.isChannel), .init("playaBed", \.playaBed),
    ]

    fileprivate enum FieldKind: UInt8 {
        case f64 = 0, i32 = 1, u8 = 2, bool = 3
    }

    /// Kodierung eines Feldes: `raw` = alle Elemente, `constant` = ein Element
    /// für alle. Der Konstant-Fall ist der Normalfall für die Felder
    /// abschaltbarer oder ruhender Physik (`disturb`, `regenPending`,
    /// `isChannel` …) und spart je Feld 5,5 MB, ohne irgendetwas zu runden.
    fileprivate enum FieldEncoding: UInt8 {
        case raw = 0, constant = 1
    }

    // MARK: - Prüfsumme

    /// FNV-1a (64 bit) — erkennt abgeschnittene/verfälschte Dateien. Bewusst
    /// keine Krypto-Hash: es geht um Datenintegrität, nicht um Manipulation.
    /// Läuft über denselben Byte-Mixer wie der Zustands-Fingerabdruck unten —
    /// Konstanten und Schleife existieren nur EINMAL.
    private static func fnv1a64(_ data: Data) -> UInt64 {
        var h = StateHasher()
        data.withUnsafeBytes { raw in
            for byte in raw.bindMemory(to: UInt8.self) { h.mix(byte: byte) }
        }
        return h.hash
    }
}

// MARK: - Zustands-Fingerabdruck (Issue #78)

/// FNV-1a-Mixer über Roh-Bits. Jedes Array geht mit LÄNGEN-Präfix ein, damit
/// „Feld leer" (abgeschaltete Physik) und „Feld verschoben" nicht kollidieren
/// können — dieselbe Rolle wie die Feld-Header im Speicherformat oben.
private struct StateHasher {
    var hash: UInt64 = 0xcbf2_9ce4_8422_2325

    mutating func mix(byte: UInt8) {
        hash = (hash ^ UInt64(byte)) &* 0x100_0000_01B3
    }
    mutating func mix(_ value: UInt64) {
        var bits = value
        for _ in 0..<8 {
            mix(byte: UInt8(truncatingIfNeeded: bits))
            bits >>= 8
        }
    }
    mutating func mix(_ value: Double) { mix(value.bitPattern) }
    mutating func mix(_ values: [Double]) {
        mix(UInt64(values.count))
        for v in values { mix(v.bitPattern) }
    }
    mutating func mix(_ values: [Int32]) {
        mix(UInt64(values.count))
        for v in values { mix(UInt64(UInt32(bitPattern: v))) }
    }
    mutating func mix(_ values: [UInt8]) {
        mix(UInt64(values.count))
        for v in values { mix(UInt64(v)) }
    }
    mutating func mix(_ values: [Bool]) {
        mix(UInt64(values.count))
        for v in values { mix(UInt64(v ? 1 : 0)) }
    }
}

extension TerrainState {
    /// Fingerabdruck des KOMPLETTEN Zustands: läuft über dieselben
    /// Inventartabellen wie das Speicherformat (`doubleFields`/`int32Fields`/
    /// `uint8Fields`/`boolFields`) plus den dort nicht tabellierten
    /// Skalar- und Mäander-Block — dieselbe Abdeckung wie `encode()`. Ein neues
    /// Feld ist damit automatisch erfasst, sobald es ins Inventar kommt;
    /// `FingerprintTests` prüft die Abdeckung tabellen-getrieben.
    ///
    /// Empfindlich auf jedes einzelne ulp (Roh-Bitmuster, kein Runden). Der Wert
    /// ist maschinen-spezifisch (System-libm): Vergleiche gelten nur auf
    /// DERSELBEN Maschine, ein Erwartungswert gehört nicht ins Repo.
    func fingerprint() -> UInt64 {
        var f = StateHasher()
        // Skalar-Block (Reihenfolge wie encode()).
        f.mix(UInt64(seed))
        f.mix(years)
        f.mix(dropsEmitted)
        f.mix(dropCarry)
        f.mix(beltCouplingCarry)
        f.mix(UInt64(flowStepCount))
        f.mix(UInt64(disturbActive ? 1 : 0))
        // Höhenbänder strukturell statt als Hand-Liste (Mirror liefert die
        // gespeicherten Eigenschaften in Deklarationsreihenfolge): eine Liste
        // könnte ein Band doppelt führen oder vergessen, ohne dass es auffällt.
        // Annahme „alle gespeichert als Double" sichert
        // FingerprintTests.testEveryStoredPropertyIsAccountedFor.
        let bands = Mirror(reflecting: heightBands).children
            .compactMap { $0.value as? Double }
        f.mix(UInt64(bands.count))
        for v in bands { f.mix(v) }
        // Feld-Inventar.
        for spec in WorldSnapshot.doubleFields { f.mix(self[keyPath: spec.path]) }
        for spec in WorldSnapshot.int32Fields { f.mix(self[keyPath: spec.path]) }
        for spec in WorldSnapshot.uint8Fields { f.mix(self[keyPath: spec.path]) }
        for spec in WorldSnapshot.boolFields { f.mix(self[keyPath: spec.path]) }
        // Mäander-Block.
        f.mix(UInt64(meanderChannels.count))
        for ch in meanderChannels {
            f.mix(UInt64(ch.nodes.count))
            for node in ch.nodes { f.mix(node.x); f.mix(node.z) }
            f.mix(ch.discharge)
        }
        f.mix(UInt64(oxbows.count))
        for ox in oxbows {
            f.mix(UInt64(ox.count))
            for node in ox { f.mix(node.x); f.mix(node.z) }
        }
        f.mix(oxbowAge)
        return f.hash
    }
}

extension Terrain {
    /// Öffentlicher Zugang zum Zustands-Fingerabdruck (für `simperf --hash`);
    /// Semantik s. `TerrainState.fingerprint()`.
    public func fingerprint() -> UInt64 { state.fingerprint() }
}

// MARK: - Lesender Feldzugriff (Rust-Brücke)

/// Werte eines Felds mit ihrem Elementtyp.
public enum FieldValues {
    case f64([Double]), f32([Float]), i32([Int32]), u32([UInt32]), u8([UInt8]), bool([Bool])
}

/// Lesender Zugang zum Feld-Inventar, `package`: nach außen reicht ihn nur
/// `SimRender.WorldField` über die Welt-Sitzung. Quelle sind dieselben Tabellen
/// wie Speicherformat und Fingerabdruck, ein neues Inventarfeld ist also ohne
/// Zutun dabei.
extension Terrain {
    package static var stateFieldNames: (f64: [String], i32: [String], u8: [String], bool: [String]) {
        (WorldSnapshot.doubleFields.map(\.name), WorldSnapshot.int32Fields.map(\.name),
         WorldSnapshot.uint8Fields.map(\.name), WorldSnapshot.boolFields.map(\.name))
    }

    /// Werte des Inventarfelds `name`; `nil` = kein Feld dieses Namens.
    package func stateValues(_ name: String) -> FieldValues? {
        let s = state
        if let f = WorldSnapshot.doubleFields.first(where: { $0.name == name }) { return .f64(s[keyPath: f.path]) }
        if let f = WorldSnapshot.int32Fields.first(where: { $0.name == name }) { return .i32(s[keyPath: f.path]) }
        if let f = WorldSnapshot.uint8Fields.first(where: { $0.name == name }) { return .u8(s[keyPath: f.path]) }
        if let f = WorldSnapshot.boolFields.first(where: { $0.name == name }) { return .bool(s[keyPath: f.path]) }
        return nil
    }

    /// Abfluss-Gewicht, das der NÄCHSTE Schritt zu Beginn sähe: `computeRain`
    /// hier gerechnet, danach kommen dessen drei Felder zurück; die Welt bleibt
    /// Bit für Bit, wie sie war. Eine Kopie der ganzen Welt kostete ein
    /// Vielfaches (`experiments/river-renderer/crates/sim/README.md`). Ändert die
    /// Welt vorübergehend, also nur für ihren Besitzer. Dieselbe Bedeutung
    /// wie `sim_flowWeight` aus `simexport`; `flowWeight` der laufenden Welt
    /// ist dagegen das Gewicht des LETZTEN Schritts.
    package func nextFlowWeight() -> [Double] {
        let before = (rain, rainWeight, runoffWeight)
        defer { (rain, rainWeight, runoffWeight) = before }
        computeRain()
        return flowWeight
    }
}

// MARK: - Fehler

public enum SnapshotError: Error, CustomStringConvertible {
    case unsupportedHostByteOrder
    case badMagic
    case unsupportedVersion(found: UInt32, expected: UInt32)
    case truncated(expected: Int, found: Int)
    case trailingBytes(count: Int)
    case checksumMismatch(expected: UInt64, found: UInt64)
    case configEncodingFailed(reason: String)
    case configDecodingFailed(reason: String)
    case fieldCountMismatch(expected: Int, found: Int)
    case fieldNameMismatch(expected: String, found: String)
    case fieldKindMismatch(field: String)
    case fieldLengthMismatch(field: String, expected: Int, found: Int)
    case invalidState(reason: String)
    case readFailed(path: String, reason: String)
    case writeFailed(path: String, reason: String)

    public var description: String {
        switch self {
        case .unsupportedHostByteOrder:
            return "Diese Plattform ist Big-Endian; das Weltformat ist Little-Endian."
        case .badMagic:
            return "Keine river-sim-Welt (Erkennungsmarke fehlt)."
        case let .unsupportedVersion(found, expected):
            return "Welt-Format Version \(found), erwartet \(expected) — "
                + "die Datei stammt aus einer anderen Programmversion und wird nicht geladen."
        case let .truncated(expected, found):
            return "Datei unvollständig: \(expected) Byte erwartet, \(found) gefunden."
        case let .trailingBytes(count):
            return "Datei hat \(count) Byte Überhang — Format passt nicht."
        case let .checksumMismatch(expected, found):
            return "Prüfsumme falsch (erwartet \(expected), gefunden \(found)) — "
                + "Datei beschädigt oder abgebrochen geschrieben."
        case let .configEncodingFailed(reason):
            return "Config nicht speicherbar: \(reason)"
        case let .configDecodingFailed(reason):
            return "Config nicht lesbar (Feld fehlt oder Typ passt nicht): \(reason)"
        case let .fieldCountMismatch(expected, found):
            return "Feldzahl \(found), erwartet \(expected) — Inventar passt nicht."
        case let .fieldNameMismatch(expected, found):
            return "Feld „\(found)“ an der Stelle von „\(expected)“ — Inventar passt nicht."
        case let .fieldKindMismatch(field):
            return "Feld „\(field)“ hat den falschen Elementtyp."
        case let .fieldLengthMismatch(field, expected, found):
            return "Feld „\(field)“: \(found) Elemente, erwartet \(expected) "
                + "(passt nicht zur Gitterauflösung der Datei)."
        case let .invalidState(reason):
            return "Welt ungültig: \(reason) — die Datei ist beschädigt und wird nicht geladen."
        case let .readFailed(path, reason):
            return "„\(path)“ nicht lesbar: \(reason)"
        case let .writeFailed(path, reason):
            return "„\(path)“ nicht schreibbar: \(reason)"
        }
    }
}

// MARK: - Byte-Ebene

/// Anhängender Schreiber. `Data` wächst amortisiert; die großen Zahlenfelder
/// gehen als Block hinein (kein Element-Append).
private struct ByteWriter {
    var data = Data()

    mutating func bytes(_ b: [UInt8]) { data.append(contentsOf: b) }
    mutating func u8(_ v: UInt8) { data.append(v) }
    mutating func u32(_ v: UInt32) { appendRaw(v.littleEndian) }
    mutating func u64(_ v: UInt64) { appendRaw(v.littleEndian) }
    mutating func f64(_ v: Double) { u64(v.bitPattern) }

    mutating func blob(_ b: Data) {
        u32(UInt32(b.count))
        data.append(b)
    }

    mutating func string(_ s: String) { blob(Data(s.utf8)) }

    private mutating func appendRaw<T>(_ value: T) {
        var v = value
        withUnsafeBytes(of: &v) { data.append(contentsOf: $0) }
    }

    /// Blocktransfer eines Zahlen-Arrays (Little-Endian-Hostspeicher).
    mutating func block<T>(_ values: [T]) {
        values.withUnsafeBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            data.append(UnsafeBufferPointer(
                start: UnsafeRawPointer(base).assumingMemoryBound(to: UInt8.self),
                count: buf.count * MemoryLayout<T>.stride))
        }
    }

    mutating func doubles(_ values: [Double]) { block(values) }

    /// Feld mit Kopf (Name, Typ, Kodierung, Länge). Sind alle Elemente gleich,
    /// wird nur eines geschrieben (`constant`).
    mutating func field<T: Equatable>(_ name: String, kind: WorldSnapshot.FieldKind,
                                      values: [T]) {
        string(name)
        u8(kind.rawValue)
        if values.count > 1, isConstant(values) {
            u8(WorldSnapshot.FieldEncoding.constant.rawValue)
            u32(UInt32(values.count))
            block([values[0]])
        } else {
            u8(WorldSnapshot.FieldEncoding.raw.rawValue)
            u32(UInt32(values.count))
            block(values)
        }
    }

    /// Gleichheit über das Bitmuster: `Double`-Vergleich würde −0.0 und 0.0
    /// verschmelzen (und NaN nie gleich finden) — beim Wiederherstellen soll
    /// exakt das gespeicherte Muster zurückkommen.
    private func isConstant<T: Equatable>(_ values: [T]) -> Bool {
        if let d = values as? [Double] {
            let first = d[0].bitPattern
            for v in d where v.bitPattern != first { return false }
            return true
        }
        let first = values[0]
        for v in values where v != first { return false }
        return true
    }
}

/// Lesender Zeiger über eine `Data`-Scheibe. Jeder Zugriff prüft die Länge —
/// eine abgeschnittene Datei wirft, statt über den Rand zu lesen.
private struct ByteReader {
    private let data: Data
    private var offset: Int

    init(_ data: Data) {
        self.data = data
        self.offset = 0
    }

    var remaining: Int { data.count - offset }

    private mutating func advance(_ n: Int) throws -> Range<Data.Index> {
        guard n >= 0, remaining >= n else {
            let maxSafe = Int.max - offset
            let exp = n > maxSafe ? Int.max : offset + max(0, n)
            throw SnapshotError.truncated(expected: exp, found: data.count)
        }
        let start = data.startIndex + offset
        offset += n
        return start..<(start + n)
    }

    mutating func take(_ n: Int) throws -> Data { data[try advance(n)] }

    mutating func u8() throws -> UInt8 { try scalar(UInt8.self) }
    mutating func u32() throws -> UInt32 { UInt32(littleEndian: try scalar(UInt32.self)) }
    mutating func u64() throws -> UInt64 { UInt64(littleEndian: try scalar(UInt64.self)) }
    mutating func f64() throws -> Double { Double(bitPattern: try u64()) }

    mutating func blob() throws -> Data {
        let raw = try u32()
        guard let len = Int(exactly: raw) else {
            let maxSafe = UInt64(Int.max) - UInt64(offset)
            let exp = offset + Int(min(UInt64(raw), maxSafe))
            throw SnapshotError.truncated(expected: exp, found: data.count)
        }
        return try take(len)
    }

    mutating func string() throws -> String {
        String(decoding: try blob())
    }

    private mutating func scalar<T>(_ type: T.Type) throws -> T {
        let size = MemoryLayout<T>.size
        let range = try advance(size)
        var value: T?
        data.withUnsafeBytes { raw in
            guard let baseAddress = raw.baseAddress else { return }
            let base = baseAddress.advanced(by: range.lowerBound - data.startIndex)
            value = base.loadUnaligned(as: T.self)
        }
        guard let result = value else {
            throw SnapshotError.truncated(expected: offset - size, found: data.count)
        }
        return result
    }

    /// Blocktransfer in ein frisches Array (keine Zwischenkopie je Element).
    mutating func block<T>(_ count: Int, _ type: T.Type) throws -> [T] {
        let range = try advance(count * MemoryLayout<T>.stride)
        guard count > 0 else { return [] }
        let source = data
        return [T](unsafeUninitializedCapacity: count) { buf, initialized in
            source.copyBytes(to: buf, from: range)
            initialized = count
        }
    }

    mutating func doubles(_ count: Int) throws -> [Double] { try block(count, Double.self) }
    mutating func int32s(_ count: Int) throws -> [Int32] { try block(count, Int32.self) }
    mutating func uint8s(_ count: Int) throws -> [UInt8] { try block(count, UInt8.self) }

    /// Liest ein Feld inklusive Kopf und prüft Name, Typ und Länge gegen das
    /// Inventar (`read` liefert die Elemente der jeweiligen Breite).
    mutating func field<T, Spec>(_ spec: Spec, kind: WorldSnapshot.FieldKind, count: Int,
                                 _ read: (inout ByteReader, Int) throws -> [T]) throws -> [T]
    where Spec: FieldSpecReading {
        let name = try string()
        guard name == spec.specName else {
            throw SnapshotError.fieldNameMismatch(expected: spec.specName, found: name)
        }
        guard try u8() == kind.rawValue else {
            throw SnapshotError.fieldKindMismatch(field: name)
        }
        let encoding = try u8()
        let length = Int(try u32())
        let allowed = spec.specMayBeEmpty ? [0, count] : [count]
        guard allowed.contains(length) else {
            throw SnapshotError.fieldLengthMismatch(field: name, expected: count, found: length)
        }
        switch encoding {
        case WorldSnapshot.FieldEncoding.constant.rawValue:
            let one = try read(&self, 1)
            guard let value = one.first else {
                throw SnapshotError.fieldLengthMismatch(field: name, expected: count, found: 0)
            }
            return [T](repeating: value, count: length)
        case WorldSnapshot.FieldEncoding.raw.rawValue:
            return try read(&self, length)
        default:
            throw SnapshotError.fieldKindMismatch(field: name)
        }
    }
}

/// Nur damit der Feldleser die beiden Inventar-Angaben lesen kann, ohne den
/// generischen `FieldSpec<T>` nach außen zu tragen.
private protocol FieldSpecReading {
    var specName: String { get }
    var specMayBeEmpty: Bool { get }
}

extension WorldSnapshot.FieldSpec: FieldSpecReading {
    var specName: String { name }
    var specMayBeEmpty: Bool { mayBeEmpty }
}

private extension String {
    /// ASCII/UTF-8-Bytes → String; unlesbare Bytes ergeben einen leeren Namen
    /// und damit einen sauberen `fieldNameMismatch`.
    init(decoding data: Data) {
        self = String(data: data, encoding: .utf8) ?? ""
    }
}

// MARK: - Config-Serialisierung

// `SimConfig`, `HydraulicParams` und `HeightBands` sind Codable-**synthetisiert**
// (die Konformität steht bei der jeweiligen Typdeklaration, weil Swift die
// Synthese nur in der Ursprungsdatei erzeugt): die Datei bekommt damit
// automatisch jede neue Stellschraube aus `Config.swift`, ohne dass hier eine
// Liste nachgezogen werden muss — eine vergessene Stellschraube wäre ein stiller
// Determinismus-Bruch. `Equatable` ist der Wächter dafür: der Round-Trip-Test
// vergleicht die ganze Config, nicht einzelne Felder.

// `ErosionFilter.Params` ist ebenfalls synthetisiert. Nur seine drei
// GLSL-Vektor-Gruppen kodieren sich von Hand, und zwar als Array fester Länge
// in Komponenten-Reihenfolge (x, y, z, w): so standen sie als Tupel in der
// Datei, und so bleiben sie, damit vorhandene Spielstände ohne Versionssprung
// weiter laden (Issue #266). Eine falsche Länge ist ein
// Dekodier-Fehler. Wächter: `WorldSnapshotTests.testPreErosionParamsKeepTheirFileFormat`
// (Fixture aus dem Tupel-Stand).

extension ErosionFilter.Params.Rounding: Codable {
    public init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        self.init(ridge: try c.decode(Double.self), crease: try c.decode(Double.self),
                  inputMultiplier: try c.decode(Double.self),
                  octaveMultiplier: try c.decode(Double.self))
        try requireEnd(c)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(contentsOf: [ridge, crease, inputMultiplier, octaveMultiplier])
    }
}

extension ErosionFilter.Params.Onset: Codable {
    public init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        self.init(input: try c.decode(Double.self), octave: try c.decode(Double.self),
                  ridgeMapInput: try c.decode(Double.self),
                  ridgeMapOctave: try c.decode(Double.self))
        try requireEnd(c)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(contentsOf: [input, octave, ridgeMapInput, ridgeMapOctave])
    }
}

extension ErosionFilter.Params.AssumedSlope: Codable {
    public init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        self.init(slope: try c.decode(Double.self), amount: try c.decode(Double.self))
        try requireEnd(c)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(contentsOf: [slope, amount])
    }
}

private func requireEnd(_ c: UnkeyedDecodingContainer) throws {
    guard c.isAtEnd else {
        throw DecodingError.dataCorruptedError(
            in: c, debugDescription: "Vektor-Länge der Pre-Erosions-Parameter passt nicht")
    }
}
