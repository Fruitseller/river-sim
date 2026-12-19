import Foundation
import XCTest

/// Zugriff auf die ECHTEN Quelltexte der anderen Schichten (Shader, GDScript,
/// GDExtension) aus den headless-Tests heraus.
///
/// Warum Textvergleich: die Kalibrier-Zahlen stehen zwangsläufig doppelt — hier
/// als Swift-Konstante, dort als GLSL-/GDScript-Literal. Keine dieser Schichten
/// ist headless AUSFÜHRBAR (Shader nur auf der GPU, Extension nur nach ~20 min
/// Build), ihr Quelltext aber lesbar. Der Vergleich ist damit die einzige
/// Testebene, die Drift überhaupt bemerkt — Wächter für `WaterRender` und
/// `RenderContract`.
enum RepoSource {

    /// Verzeichnis der GDExtension-Quellen (relativ zur Repo-Wurzel).
    static let extensionDirectory = "Extension/Sources/RiverSimGD"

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
                             "\(relativePath) fehlt oder ist umbenannt — die "
                             + "Kalibrierung wäre damit ungeprüft")
    }

    /// Erste Capture-Gruppe (ohne Gruppe der ganze Treffer) aller Treffer von
    /// `pattern` in `text`, in Reihenfolge. Für Rohtext ohne Sprachregel in
    /// `SourceProbe` (`.py`, `.md`, `.import`, Ausschnitte daraus); Quelltext
    /// mit Sprachregel fragt `SourceProbe.captures(pattern:)` auf der Code-Sicht.
    static func captures(_ pattern: String, in text: String) throws -> [String] {
        let regex = try NSRegularExpression(pattern: pattern)
        return regex.matches(in: text, range: NSRange(text.startIndex..., in: text)).compactMap { m in
            Range(m.range(at: m.numberOfRanges > 1 ? 1 : 0), in: text).map { String(text[$0]) }
        }
    }

    /// s. `file(_:)` — als `SourceProbe`, Sprache nach Dateiendung. Die Wächter
    /// matchen damit auf der Code-Sicht: eine auskommentierte Zeile der
    /// Gegenseite erfüllt keinen Vertrag mehr (Issue #83).
    static func probe(_ relativePath: String) throws -> SourceProbe {
        let language: SourceProbe.Language
        switch (relativePath as NSString).pathExtension {
        case "swift": language = .swift
        case "gd": language = .gdscript
        case "gdshader", "gdshaderinc", "glsl": language = .gdshader
        default:
            // Laut fehlschlagen, nie überspringen: ein Skip hier wäre genau die
            // stille Entschärfung, die `file(_:)` oben ausschließt.
            struct UnknownLanguage: Error {}
            XCTFail("Keine Sprachregel für \(relativePath) — SourceProbe.Language erweitern")
            throw UnknownLanguage()
        }
        return SourceProbe(try file(relativePath), language: language)
    }

    /// Godot-Shader samt aufgelöster `#include "res://…"` als EINE Probe:
    /// der Text, den Godot tatsächlich übersetzt. Seit Issue #264 teilen
    /// Terrain, Bänder, Korridor und Ozean ihre Helfer über Includes; ein
    /// Wächter, der „liest der Terrain-Shader X über Y?" fragt, muss den
    /// eingebundenen Helfer mitsehen. Das ist eine Text-Sicht, kein
    /// Präprozessor: jede Datei wird höchstens einmal eingesetzt, auch eine
    /// ohne Include-Wächter (`#ifndef`), die Godot bei doppelter Einbindung
    /// mit doppelten Definitionen ablehnen würde, und bedingte Blöcke
    /// (`#ifdef`) bleiben unausgewertet stehen. Für Struktur-Fragen („liest
    /// Shader X die Uniform Y?") genügt das; ob der Shader übersetzt, prüft
    /// erst Godot (`game/tests`).
    static func shader(_ relativePath: String) throws -> SourceProbe {
        var seen = Set<String>()
        func expand(_ path: String) throws -> String {
            guard seen.insert(path).inserted else { return "" }
            var lines: [String] = []
            for line in try file(path).components(separatedBy: "\n") {
                let trimmed = line.trimmingCharacters(in: .whitespaces)
                let prefix = "#include \"res://"
                if trimmed.hasPrefix(prefix), trimmed.hasSuffix("\"") {
                    let target = trimmed.dropFirst(prefix.count).dropLast()
                    lines.append(try expand("game/" + target))
                } else {
                    lines.append(line)
                }
            }
            return lines.joined(separator: "\n")
        }
        return SourceProbe(try expand(relativePath), language: .gdshader)
    }

    /// ALLE Swift-Quellen der GDExtension als EINE Probe.
    ///
    /// Die Verträge fragen „steht dieser Wert in der Brücke?", nicht „steht er in
    /// DIESER Datei": seit Issue #53 liegt die Render-Aufbereitung in mehreren
    /// Modulen neben `SimNode`, und ein Umzug zwischen ihnen darf den Wächter
    /// weder brechen noch heimlich entschärfen. Der generierte Build-Stempel
    /// (Unterordner `Generated/`) fällt weg, weil hier nicht rekursiv gesucht
    /// wird — er enthält ohnehin nur einen Hash.
    ///
    /// Die Dateien sind alphabetisch aneinandergefügt — Reihenfolge-sensible
    /// Abfragen (`captures` & Co.) verweigern sich auf dieser Probe deshalb
    /// laut, s. `SourceProbe.captures(pattern:)`.
    static func extensionSources() throws -> SourceProbe {
        let directory = try root().appendingPathComponent(extensionDirectory)
        let names = try XCTUnwrap(
            try? FileManager.default.contentsOfDirectory(atPath: directory.path),
            "\(extensionDirectory) fehlt — die Kalibrierung wäre damit ungeprüft")
            .filter { $0.hasSuffix(".swift") }
            .sorted()
        XCTAssertFalse(names.isEmpty, "Keine Swift-Quellen in \(extensionDirectory)")
        let joined = try names
            .map { try file("\(extensionDirectory)/\($0)") }
            .joined(separator: "\n")
        return SourceProbe(joined, language: .swift, joinedFromMultipleFiles: true)
    }

    /// Alle GDScript-Dateien unter `directory` (rekursiv), als Pfade relativ
    /// zur Repo-Wurzel, sortiert. Für Wächter, die eine Regel über ALLE
    /// Skripte legen statt über eine benannte Datei.
    static func gdscripts(under directory: String) throws -> [String] {
        try files(under: directory, suffixes: [".gd"])
    }

    /// Alle Dateien unter `directory` (rekursiv) mit einer der Endungen, als
    /// Pfade relativ zur Repo-Wurzel, sortiert; `.godot/` bleibt außen vor.
    static func files(under directory: String, suffixes: [String]) throws -> [String] {
        let base = try root()
        let enumerator = try XCTUnwrap(
            FileManager.default.enumerator(atPath: base.appendingPathComponent(directory).path),
            "\(directory) fehlt")
        let paths = enumerator.compactMap { $0 as? String }
            .filter { path in suffixes.contains { path.hasSuffix($0) } && !path.hasPrefix(".godot/") }
            .map { "\(directory)/\($0)" }
            .sorted()
        XCTAssertFalse(paths.isEmpty, "Keine Dateien \(suffixes) unter \(directory)")
        return paths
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

/// Double in der Schreibweise, in der er in Shader-/GDScript-Quelltext stehen
/// MUSS, damit der Vergleich greift: Swifts eigene Ausgabe (kürzeste
/// rundreise-treue Form, immer mit Dezimalpunkt — also stets ein gültiges
/// GLSL-Float). Praktische Folge: im Shader steht `0.7`, nicht `0.70`.
///
/// Die Auflage ist mit Issue #83 BEWUSST bestätigt statt wegnormalisiert:
/// eine Zahlen-Normalisierung müsste jedes Float-Literal der Gegenseite
/// umschreiben — auch in GDScript-Zeichenketten und Format-Strings — und
/// kaufte damit eine eigene Fehlerklasse ein, um einen Fehlschlag zu sparen,
/// der ohnehin laut ist: der Wächter nennt im Hinweis die erwartete
/// Schreibweise wörtlich.
func glsl(_ value: Double) -> String { "\(value)" }

/// s. `glsl(_:)` — für Farb-Tripel.
func glsl(_ color: (r: Double, g: Double, b: Double)) -> String {
    "vec3(\(color.r), \(color.g), \(color.b))"
}
