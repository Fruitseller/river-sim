import Foundation
import XCTest

/// Quelltext-Wächter der Schattenkarte des Geländes (`game/scripts/SunBake.gd`,
/// Messung: `docs/perf-measurements.md` § XXI).
///
/// Mit der Karte werfen die Gelände-Kacheln keinen Kaskadenschatten mehr. Ein
/// beleuchteter Shader ohne die Einbindung stünde deshalb ganz ohne
/// Geländeschatten da, und einer, der `SUN_BAKE_FRAGMENT` nicht ruft, läse in
/// `light()` eine ungesetzte Varying. CI übersetzt keinen dieser Shader
/// (Dummy-Renderer bzw. Software-GL ohne RenderingDevice), also hält dieser
/// Wächter die Struktur fest; was gerechnet wird, prüft `game/tests/sun_bake.gd`
/// mit Fenster.
final class SunBakeContractTests: XCTestCase {

    static let include = "res://shaders/sun_bake.gdshaderinc"

    /// Jeder Spatial-Shader, den die Sonne beleuchtet (nicht `unshaded`),
    /// bindet die Schattenkarte ein und ruft `SUN_BAKE_FRAGMENT` als letzte
    /// Anweisung von `fragment()`: davor gesetzte Werte (`SPECULAR`) reisen
    /// mit, und kein früher Ausstieg lässt die Varyings ungesetzt.
    func testEveryLitSpatialShaderReadsTheShadowMap() throws {
        var lit: [String] = []
        for path in try RepoSource.files(under: "game/shaders", suffixes: [".gdshader"]) {
            let probe = try RepoSource.shader(path)
            let head = probe.code.components(separatedBy: "\n")
                .filter { $0.hasPrefix("shader_type") || $0.hasPrefix("render_mode") }
                .joined(separator: " ")
            guard head.contains("shader_type spatial"), !head.contains("unshaded") else { continue }
            lit.append(path)
            XCTAssertTrue(try Self.includes(path),
                          "\(path): beleuchteter Shader ohne \(Self.include); mit der Schattenkarte "
                          + "wirft das Gelände keinen Kaskadenschatten mehr auf ihn")
            let body = try XCTUnwrap(Self.body(of: "void fragment()", in: probe.code),
                                     "\(path): fragment() nicht gefunden")
            let statements = body.components(separatedBy: "\n")
                .map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            XCTAssertTrue(statements.last?.hasPrefix("SUN_BAKE_FRAGMENT(") ?? false,
                          "\(path): SUN_BAKE_FRAGMENT ist nicht die letzte Anweisung von fragment()")
            XCTAssertFalse(statements.contains("return;"),
                           "\(path): fragment() steigt früh aus, light() läse ungesetzte Varyings")
        }
        // Gelände, Meer, Band, die drei Korridor-Fassungen und die Bäume.
        XCTAssertGreaterThanOrEqual(lit.count, 7, "zu wenige beleuchtete Shader gefunden: \(lit)")
    }

    /// Die Einbindung lässt gl_compatibility unberührt: dort gibt es keine
    /// Karte, und das Sampler-Budget des Terrain-Shaders ist voll (#336).
    /// Uniforms, Varyings und `light()` stehen deshalb nur im anderen Zweig.
    func testCompatibilityBranchStaysEmpty() throws {
        let lines = try RepoSource.probe("game/shaders/sun_bake.gdshaderinc").code
            .components(separatedBy: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        let start = try XCTUnwrap(lines.firstIndex(of: "#if CURRENT_RENDERER == RENDERER_COMPATIBILITY"))
        let middle = try XCTUnwrap(lines[start...].firstIndex(of: "#else"))
        let compat = lines[(start + 1)..<middle].filter { !$0.isEmpty }
        XCTAssertEqual(compat, ["#define SUN_BAKE_FRAGMENT(world_pos)"],
                       "Der Compatibility-Zweig deklariert mehr als das leere Makro")
    }

    /// `SunBake._push` schreibt die Push-Konstanten in der Reihenfolge von
    /// `Params` in bake.glsl; eine Vertauschung übersetzt ohne Fehler und
    /// rechnet falsche Schatten.
    func testPushConstantsMatchTheShaderBlock() throws {
        let glsl = try RepoSource.probe("game/shaders/sun_bake/bake.glsl").code
        let block = try XCTUnwrap(Self.body(of: "uniform Params", in: glsl))
        var fields: [String] = []
        for line in block.components(separatedBy: "\n") {
            let words = line.replacingOccurrences(of: ";", with: " ")
                .split(whereSeparator: \.isWhitespace).map(String.init)
            guard words.count >= 2 else { continue }
            switch words[0] {
            case "float": fields.append(words[1])
            case "vec2": fields += ["\(words[1]).x", "\(words[1]).y"]
            default: XCTFail("Params: unbekannter Typ \(words[0])")
            }
        }
        let script = try RepoSource.probe("game/scripts/SunBake.gd")
        let packed = try XCTUnwrap(
            script.captures(pattern: #"return PackedFloat32Array\(\[([^\]]+)\]\)\.to_byte_array\(\)"#).first,
            "SunBake._push packt die Push-Konstanten nicht mehr als PackedFloat32Array")
        let written = packed.components(separatedBy: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .map { $0.hasPrefix("float(") ? String($0.dropFirst(6).dropLast()) : $0 }
        XCTAssertEqual(written, fields)
        XCTAssertEqual(fields.count % 4, 0, "Push-Konstanten füllen keinen 16-Byte-Block")
    }

    /// Main schaltet die Karte nur auf dem Standardweg ein, gibt ihr alle
    /// beleuchteten Materialien und meldet beide Gelände-Uploads.
    func testMainWiresTheShadowMap() throws {
        let main = try RepoSource.probe("game/scripts/Main.gd")
        assertContains(main, "if amplifier != null and forest_trees != null and OS.get_environment(\"RS_SUN_BAKE\") != \"0\":",
                       hint: "Die Schattenkarte hängt nicht mehr an Verfeinerung, Einzelbäumen und RS_SUN_BAKE")
        for needle in ["lit_mats.assign(water_mats)", "lit_mats.append_array(corridor.materials())",
                       "lit_mats.append(forest_trees.material)"] {
            assertContains(main, needle, hint: "Ein beleuchtetes Material liest die Schattenkarte nicht")
        }
        // Beide Uploads melden sich, und beide mit der Dauer der Höhenblende:
        // eine längere Blende hielte den Schatten des nächsten Stands auf.
        for needle in ["sun_bake.mark_dirty(height_fade.seconds if _texture_fading() else 0.0)",
                       "sun_bake.mark_dirty(height_fade.seconds if relief_mix < 1.0 else 0.0)"] {
            assertContains(main, needle, hint: "Ein Gelände-Upload meldet sich nicht im Takt der Höhe bei der Schattenkarte")
        }
    }

    /// Der Leerlauf hält den Renderloop erst an, wenn die Karte den gezeigten
    /// Stand trägt: sonst fröre das Pausenbild nach „Neu", Laden oder einem
    /// langen Sprung mit dem Schatten des vorigen Stands ein.
    func testIdleWaitsForTheShadowMap() throws {
        let main = try RepoSource.probe("game/scripts/Main.gd")
        assertContains(main, "and not (sun_bake != null and sun_bake.busy())",
                       hint: "Der Leerlauf wartet nicht auf die Schattenkarte")
        let script = try RepoSource.probe("game/scripts/SunBake.gd")
        assertContains(script, "return enabled and (dirty or _baking or blend < 1.0)",
                       hint: "SunBake.busy deckt ausstehend, unterwegs und Blende nicht mehr ab")
    }

    /// Bindet der Shader die Schattenkarte ein, direkt oder über ein Include?
    static func includes(_ path: String, seen: Set<String> = []) throws -> Bool {
        guard !seen.contains(path) else { return false }
        for line in try RepoSource.probe(path).code.components(separatedBy: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            guard trimmed.hasPrefix("#include \"res://"), trimmed.hasSuffix("\"") else { continue }
            let target = String(trimmed.dropFirst("#include \"".count).dropLast())
            if target == include { return true }
            if try includes("game/" + target.dropFirst("res://".count), seen: seen.union([path])) { return true }
        }
        return false
    }

    /// Text zwischen der öffnenden Klammer nach `marker` und ihrer schließenden.
    static func body(of marker: String, in code: String) -> String? {
        guard let at = code.range(of: marker),
              let open = code[at.upperBound...].firstIndex(of: "{") else { return nil }
        var depth = 0
        for index in code[open...].indices {
            switch code[index] {
            case "{": depth += 1
            case "}":
                depth -= 1
                if depth == 0 { return String(code[code.index(after: open)..<index]) }
            default: break
            }
        }
        return nil
    }
}
