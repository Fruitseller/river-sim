import Foundation
import XCTest

/// Vertrag zwischen dem Packskript der Scan-Materialien
/// (`scripts/look/pack_scan_materials.py`) und dem Shader-Include, das die
/// gepackten Texture2DArrays liest (`game/shaders/scan_material.gdshaderinc`,
/// Issue #259).
///
/// Der Shader ist die eine Quelle: das Skript liest `SCAN_ALBEDO_MEAN` von dort
/// und prüft beim Packen die Ebenen-Indizes. Gepackt wird aber selten (die
/// Quellen liegen nicht im Repo, s. `game/assets/materials/MANIFEST.md`), und
/// CI führt das Skript nie aus. Wer im Shader die `SCAN_*`-Indizes umnummeriert,
/// liest sonst still die falsche Ebene der eingecheckten PNGs. Deshalb prüft
/// dieser Wächter dieselbe Zuordnung ohne Packlauf, dazu die Ebenenzahl der
/// eingecheckten PNGs (`slices/vertical` der `.import`-Dateien) gegen `LAYERS`.
/// Die REIHENFOLGE in den PNGs sieht er nicht: wer `LAYERS` und `SCAN_*`
/// gemeinsam umsortiert, muss neu packen.
///
/// Geprüft ist nur die Richtung `LAYERS` → Shader: ein zusätzlicher
/// Ebenen-Index im Shader ohne `LAYERS`-Eintrag fällt nicht auf, weil
/// Ebenen-Indizes und Stellwerte (`SCAN_ROCK_TILE`, …) dasselbe Präfix tragen.
///
/// Dasselbe gilt für den WERT von `SCAN_ALBEDO_MEAN`: die PNGs sind auf ihn
/// normiert, der Shader teilt durch ihn. Das Packskript druckt die Zeile für
/// `MANIFEST.md` mit aus, und der Wächter vergleicht den dort notierten Wert
/// mit dem Shader. Dass MANIFEST und PNGs zusammengehören, sieht er nicht:
/// wer die Konstante ändert, packt neu und übernimmt die Zeile aus dem
/// Packprotokoll.
final class ScanMaterialPackTests: XCTestCase {

    private static let script = "scripts/look/pack_scan_materials.py"
    private static let shader = "game/shaders/scan_material.gdshaderinc"
    private static let manifest = "game/assets/materials/MANIFEST.md"

    func testShaderAlbedoMeanMatchesTheManifest() throws {
        let shaderMean = try RepoSource.probe(Self.shader)
            .captures(pattern: #"const\s+float\s+SCAN_ALBEDO_MEAN\s*=\s*([-+0-9.eE]+)\s*;"#)
        let packedMean = try Self.captures(#"Gepackt mit `SCAN_ALBEDO_MEAN = ([-+0-9.eE]+)`"#,
                                           in: RepoSource.file(Self.manifest))
        XCTAssertEqual(shaderMean.count, 1, "\(Self.shader): SCAN_ALBEDO_MEAN nicht genau einmal")
        XCTAssertEqual(packedMean.count, 1, "\(Self.manifest): gepackter SCAN_ALBEDO_MEAN fehlt")
        XCTAssertEqual(shaderMean.first.flatMap(Double.init), packedMean.first.flatMap(Double.init),
                       "SCAN_ALBEDO_MEAN im Shader ≠ Wert, mit dem die PNGs gepackt sind: "
                       + "neu packen und \(Self.manifest) nachtragen")
    }

    func testPackLayerOrderMatchesShaderIndices() throws {
        let python = try RepoSource.file(Self.script)
        let layers = try Self.captures(#"(?m)^\s*\("(\w+)",\s*""#, in: python)
        XCTAssertFalse(layers.isEmpty, "\(Self.script): keine Ebene in LAYERS gefunden")
        let consts = Dictionary(
            try RepoSource.probe(Self.shader)
                .pairs(pattern: #"const\s+float\s+(SCAN_\w+)\s*=\s*([-+0-9.eE]+)\s*;"#),
            uniquingKeysWith: { first, _ in first })
        for texture in ["scan_albedo", "scan_normal"] {
            let path = "game/assets/materials/\(texture).png.import"
            let slices = try Self.captures(#"(?m)^slices/vertical=(\d+)$"#, in: RepoSource.file(path))
            XCTAssertEqual(slices, [String(layers.count)],
                           "\(path): Ebenenzahl der gepackten Textur ≠ \(layers.count) Ebenen in LAYERS")
        }
        for (index, name) in layers.enumerated() {
            let key = "SCAN_\(name.uppercased())"
            let value = try XCTUnwrap(consts[key].flatMap(Double.init),
                                      "\(Self.shader): \(key) fehlt (Ebene \(index) in LAYERS)")
            XCTAssertEqual(value, Double(index),
                           "\(key) steht im Shader auf \(value), in LAYERS an Platz \(index)")
        }
    }

    func testPackScriptReadsTheAlbedoMeanFromTheShader() throws {
        let python = try RepoSource.file(Self.script)
        // Auf die Zuweisung selbst, nicht auf den Text: der Docstring nennt
        // den Shader ebenfalls.
        XCTAssertEqual(try Self.captures(#"(?m)^SHADER\s*=.*("game/shaders/scan_material\.gdshaderinc")"#,
                                         in: python).count, 1,
                       "Das Packskript liest den Vertrag nicht mehr aus dem Shader")
        // Zeilenverankert auf Code (kein führendes `#`): eine auskommentierte
        // Zeile erfüllt keinen Vertrag (#83). Docstrings liest das Muster mit;
        // die des Skripts nennen keine dieser Zeilen wörtlich.
        XCTAssertEqual(try Self.captures(#"(?m)^[ \t]*return\b.*"SCAN_ALBEDO_MEAN""#,
                                         in: python).count, 1,
                       "Das Packskript nimmt SCAN_ALBEDO_MEAN nicht aus dem Shader")
        // Positive Bindung: die Normierung rechnet mit dem Rückgabewert von
        // `shader_contract()`, nicht mit einer eigenen Zahl. Gepinnt ist nur,
        // DASS die Normierung `albedo_mean` liest, nicht ihr Epsilon.
        XCTAssertEqual(try Self.captures(#"(?m)^\s*albedo_mean\s*=\s*shader_contract\(\)\s*$"#, in: python).count, 1,
                       "pack() holt albedo_mean nicht aus shader_contract()")
        XCTAssertEqual(try Self.captures(#"(?m)^[ \t]*lin \*=.*\balbedo_mean\b"#,
                                         in: python).count, 1,
                       "Die Normierung rechnet nicht mit albedo_mean")
        XCTAssertTrue(try Self.captures(#"(?m)^\s*ALBEDO_MEAN\s*=\s*[0-9.]"#, in: python).isEmpty,
                      "Das Packskript führt den Albedo-Mittelwert wieder als eigene Zahl")
    }

    /// Erste Capture-Gruppe (bzw. ganzer Treffer) aller Treffer, in Reihenfolge.
    private static func captures(_ pattern: String, in text: String) throws -> [String] {
        let regex = try NSRegularExpression(pattern: pattern)
        let range = NSRange(text.startIndex..., in: text)
        return regex.matches(in: text, range: range).compactMap { m in
            Range(m.range(at: m.numberOfRanges > 1 ? 1 : 0), in: text).map { String(text[$0]) }
        }
    }
}
