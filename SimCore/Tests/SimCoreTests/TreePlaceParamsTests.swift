import Foundation
import XCTest

/// Parameter-Block der Baum-Platzierung (`game/shaders/tree_place.glsl`,
/// std140-Block `Params`) gegen die GDScript-Seite, die seine Bytes baut
/// (`PARAMS` in `game/scripts/ForestTrees.gd`, Issue #265).
///
/// Der Block besteht aus benannten `float`-Feldern, die Byte-Reihenfolge ist
/// die Feldreihenfolge; danach folgen die Frustum-Ebenen. ForestTrees.gd
/// schreibt die Werte über `PARAMS` in genau dieser Reihenfolge. Weicht die
/// Liste vom Shader ab, landet ein Wert still im falschen Feld: der Shader
/// sieht nur Bytes, Godot prüft nur die Puffergröße.
final class TreePlaceParamsTests: XCTestCase {

    func testTreePlaceParamsMatchTheShader() throws {
        let shader = try RepoSource.probe("game/shaders/tree_place.glsl")
        let block = try XCTUnwrap(
            try shader.captures(pattern: #"(?s)std140\) uniform Params \{(.*?)\} p;"#).first,
            "tree_place.glsl: Block Params fehlt")
        // Hinter den Skalaren steht genau das Frustum-Feld. std140 legt ein
        // vec4-Array auf 16 Byte, die Skalare davor müssen also auf 16 Byte
        // enden, sonst entstünde eine Lücke, die GDScript nicht kennt.
        let gdPlanes = try RepoSource.probe("game/scripts/ForestTrees.gd")
            .captures(pattern: #"const PLANE_COUNT := ([0-9]+)"#)
        XCTAssertEqual(gdPlanes.count, 1, "ForestTrees.gd: `const PLANE_COUNT` fehlt")
        let planeCount = gdPlanes.first ?? "?"
        // Die Puffergröße leitet ForestTrees.gd aus PARAMS und PLANE_COUNT ab
        // (`params_bytes_size`); PLANE_COUNT muss also das Array im Block sein.
        let parts = block.components(separatedBy: "vec4 planes[\(planeCount)];")
        XCTAssertEqual(parts.count, 2,
                       "tree_place.glsl: `vec4 planes[\(planeCount)];` (PLANE_COUNT aus ForestTrees.gd) fehlt im Block Params")
        XCTAssertEqual(parts.last?.trimmingCharacters(in: .whitespacesAndNewlines), "",
                       "tree_place.glsl: nach `planes` darf im Block nichts mehr folgen")
        var fields: [String] = []
        for line in parts[0].split(separator: "\n") {
            let text = line.trimmingCharacters(in: .whitespaces)
            if text.isEmpty { continue }
            let name = try Self.captures(#"^float (\w+);$"#, in: text)
            XCTAssertEqual(name.count, 1, "tree_place.glsl: kein float-Feld vor `planes`: \(text)")
            fields += name
        }
        XCTAssertEqual(fields.count % 4, 0, "tree_place.glsl: Skalare vor `planes` nicht auf 16 Byte")

        let gd = try RepoSource.probe("game/scripts/ForestTrees.gd")
        let list = try XCTUnwrap(try gd.captures(pattern: #"(?s)const PARAMS := \[(.*?)\]"#).first,
                                 "ForestTrees.gd: PARAMS fehlt")
        let params = try Self.captures(#""(\w+)""#, in: list)
        XCTAssertEqual(params, fields,
                       "PARAMS in ForestTrees.gd weicht vom Block Params in tree_place.glsl ab "
                       + "(Name oder Reihenfolge)")

        // Zweite Hälfte des Vertrags: die Werte-Tabelle in `_params` trägt genau
        // die Felder aus PARAMS außer den Füllfeldern `pad*`. Die `assert`s in
        // ForestTrees.gd laufen nur mit RenderingDevice im Debug-Build, also nie
        // in CI; ein Tippfehler im Schlüssel fiele sonst erst im Bild auf.
        let table = try XCTUnwrap(try gd.captures(pattern: #"(?s)var values := \{(.*?)\n\t\}"#).first,
                                  "ForestTrees.gd: Werte-Tabelle `var values := {…}` fehlt")
        let keys = try Self.captures(#""(\w+)":"#, in: table)
        XCTAssertEqual(keys.count, Set(keys).count, "ForestTrees.gd: doppelter Schlüssel in `values`")
        XCTAssertEqual(Set(keys), Set(params.filter { !$0.hasPrefix("pad") }),
                       "Schlüssel von `values` in ForestTrees.gd weichen von PARAMS (ohne pad*) ab")
    }

    private static func captures(_ pattern: String, in text: String) throws -> [String] {
        let regex = try NSRegularExpression(pattern: pattern)
        return regex.matches(in: text, range: NSRange(text.startIndex..., in: text)).compactMap {
            Range($0.range(at: 1), in: text).map { String(text[$0]) }
        }
    }
}
