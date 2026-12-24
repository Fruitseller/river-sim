import Foundation
import XCTest

/// Zugriff auf Quelltexte des Repos aus den headless-Tests heraus, für
/// Verträge, die sich hier nicht ausführen lassen: die Rust-Brücke ist ein
/// eigenes Swift-Paket, und Regeln wie „nur ein Schreiber" oder „eine Quelle"
/// stehen im Quelltext, nicht im Ergebnis.
enum RepoSource {

    /// Die C-ABI, über die das Rust-Spiel die Sim fährt.
    static let bridge = "experiments/river-renderer/simbridge/Sources/RiverSimBridge/Bridge.swift"

    /// Datei relativ zur Repo-Wurzel lesen.
    ///
    /// `XCTSkip` NUR, wenn die Repo-Wurzel selbst nicht erreichbar ist (das
    /// Package woanders ausgecheckt) — dann kann der Vergleich prinzipiell nicht
    /// laufen. Steht die Wurzel und fehlt die Datei, ist sie umbenannt oder
    /// verschoben worden: dann MUSS der Test rot werden, sonst überspringt sich
    /// genau die Drift weg, die er abfangen soll.
    static func file(_ relativePath: String) throws -> String {
        let url = try root().appendingPathComponent(relativePath)
        return try XCTUnwrap(try? String(contentsOf: url, encoding: .utf8),
                             "\(relativePath) fehlt oder ist umbenannt — der "
                             + "Vertrag wäre damit ungeprüft")
    }

    /// s. `file(_:)` — als `SourceProbe` für Swift-Quellen: eine
    /// auskommentierte Zeile erfüllt keinen Vertrag (Issue #83).
    static func probe(_ relativePath: String) throws -> SourceProbe {
        SourceProbe(try file(relativePath))
    }

    private static func root() throws -> URL {
        // #filePath = <repo>/SimCore/Tests/SimCoreTests/RepoSource.swift
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }
        let marker = root.appendingPathComponent("AGENTS.md")
        guard FileManager.default.fileExists(atPath: marker.path) else {
            throw XCTSkip("Repo-Wurzel nicht erreichbar (\(root.path) ohne AGENTS.md)")
        }
        return root
    }
}

/// Enthält die Probe den erwarteten Quelltext-Ausschnitt? `hint` sagt, WELCHE
/// Kopplung bricht, wenn nicht. Gematcht wird auf der Code-Sicht: eine
/// auskommentierte Zeile der Gegenseite erfüllt den Vertrag nicht.
func assertContains(_ haystack: SourceProbe, _ needle: String, hint: String,
                    file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(haystack.contains(needle),
                  "\(hint) — erwartet im Quelltext (ohne Kommentare): \(needle)",
                  file: file, line: line)
}
