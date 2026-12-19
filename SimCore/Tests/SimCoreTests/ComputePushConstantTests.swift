import Foundation
import XCTest

/// Parameter-Blöcke der Compute-Shader gegen die GDScript-Seite, die ihre
/// Bytes baut (Issue #265). Die Blöcke bestehen aus benannten `float`-Feldern;
/// die Byte-Reihenfolge ist die Feldreihenfolge. GDScript schreibt die Werte
/// über eine Namensliste in genau dieser Reihenfolge (`PUSH_CONSTANTS` in
/// TerrainAmplifier.gd, `PARAMS` in ForestTrees.gd). Weicht eine Liste vom
/// Shader ab, landet ein Wert still im falschen Feld: der Compiler sieht nur
/// Bytes, und Godot prüft nur die Gesamtgröße.
final class ComputePushConstantTests: XCTestCase {

    private static let amplifyDirectory = "game/shaders/amplify"

    func testAmplifyPushConstantsMatchTheShaders() throws {
        let gd = try RepoSource.probe("game/scripts/TerrainAmplifier.gd")
        let table = try XCTUnwrap(
            try gd.captures(pattern: #"(?s)const PUSH_CONSTANTS := \{(.*?)\n\}"#).first,
            "TerrainAmplifier.gd: PUSH_CONSTANTS fehlt")
        let layouts = Dictionary(uniqueKeysWithValues: try Self.pairs(
            #""(\w+)":\s*\[([^\]]*)\]"#, in: table).map { ($0.0, Self.names(in: $0.1)) })

        let files = try FileManager.default.contentsOfDirectory(
            at: RepoSource.root().appendingPathComponent(Self.amplifyDirectory),
            includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "glsl" }
            .map { $0.deletingPathExtension().lastPathComponent }
        var withBlock: [String] = []
        for file in files.sorted() {
            let shader = try RepoSource.probe("\(Self.amplifyDirectory)/\(file).glsl")
            guard let block = try shader.captures(
                pattern: #"(?s)layout\(push_constant, std430\) uniform \w+ \{(.*?)\} pc;"#).first
            else { continue }
            withBlock.append(file)
            let fields = try Self.floatFields(block, in: "\(file).glsl")
            XCTAssertEqual(fields.count % 4, 0,
                           "\(file).glsl: Block nicht auf 16 Byte aufgefüllt (\(fields.count) floats)")
            XCTAssertEqual(layouts[file], fields,
                           "PUSH_CONSTANTS[\"\(file)\"] in TerrainAmplifier.gd weicht vom Block in "
                           + "\(file).glsl ab (Name oder Reihenfolge)")
        }
        XCTAssertEqual(Set(layouts.keys), Set(withBlock),
                       "PUSH_CONSTANTS und die Shader mit Push-Constant-Block passen nicht zusammen")
    }

    func testTreePlaceParamsMatchTheShader() throws {
        let shader = try RepoSource.probe("game/shaders/tree_place.glsl")
        let block = try XCTUnwrap(
            try shader.captures(pattern: #"(?s)std140\) uniform Params \{(.*?)\} p;"#).first,
            "tree_place.glsl: Block Params fehlt")
        // Hinter den Skalaren steht genau das Frustum-Feld; std140 legt es
        // auf 16 Byte, also müssen die Skalare davor auf 16 Byte enden.
        let parts = block.components(separatedBy: "vec4 planes[6];")
        XCTAssertEqual(parts.count, 2, "tree_place.glsl: `vec4 planes[6];` fehlt im Block Params")
        XCTAssertTrue(parts.last?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? false,
                      "tree_place.glsl: nach `planes` darf nichts mehr folgen")
        let fields = try Self.floatFields(parts[0], in: "tree_place.glsl")
        XCTAssertEqual(fields.count % 4, 0, "tree_place.glsl: Skalare vor `planes` nicht auf 16 Byte")

        let gd = try RepoSource.probe("game/scripts/ForestTrees.gd")
        let list = try XCTUnwrap(try gd.captures(pattern: #"(?s)const PARAMS := \[(.*?)\]"#).first,
                                 "ForestTrees.gd: PARAMS fehlt")
        XCTAssertEqual(Self.names(in: list), fields,
                       "PARAMS in ForestTrees.gd weicht vom Block Params in tree_place.glsl ab")
    }

    /// Feldnamen eines Blocks; jede Zeile muss ein `float`-Feld sein.
    private static func floatFields(_ block: String, in file: String) throws -> [String] {
        var names: [String] = []
        for line in block.split(separator: "\n") {
            let text = line.trimmingCharacters(in: .whitespaces)
            if text.isEmpty { continue }
            let field = try captures(#"^float (\w+);$"#, in: text)
            XCTAssertEqual(field.count, 1, "\(file): kein float-Feld: \(text)")
            names += field
        }
        return names
    }

    private static func names(in list: String) -> [String] {
        (try? captures(#""(\w+)""#, in: list)) ?? []
    }

    private static func captures(_ pattern: String, in text: String) throws -> [String] {
        try pairs(pattern, in: text, groups: 1).map(\.0)
    }

    private static func pairs(_ pattern: String, in text: String, groups: Int = 2) throws
        -> [(String, String)] {
        let regex = try NSRegularExpression(pattern: pattern)
        return regex.matches(in: text, range: NSRange(text.startIndex..., in: text)).map { m in
            let g = (1...groups).map { Range(m.range(at: $0), in: text).map { String(text[$0]) } ?? "" }
            return (g[0], groups > 1 ? g[1] : "")
        }
    }
}
