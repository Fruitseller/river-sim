import XCTest

// Gate für Messläufe (Issue #52): Sie prüfen nichts, sondern DRUCKEN die Tabellen
// für `docs/*-measurements.md` und kosten zu viel Laufzeit für die Pflichtsuite.
//
//     RS_MEASURE=1 swift test -c release --package-path SimCore \
//         --filter testSplittingScalesWithDropRateDiagnostic
//
// `MeasurementGateTests` erzwingt: Der Methodenname endet auf `Diagnostic` GENAU
// DANN, wenn die Methode `try skipUnlessMeasuring()` aufruft. Sonst liefe ein
// Messlauf in der Pflichtsuite mit, oder ein Wächter verschwände still.

extension XCTestCase {
    /// Überspringt den Test, außer `RS_MEASURE` steht **exakt** auf `1`: ein
    /// exportiertes `RS_MEASURE=0` soll die Messläufe nicht einschalten.
    func skipUnlessMeasuring(file: StaticString = #filePath, line: UInt = #line) throws {
        try XCTSkipUnless(
            ProcessInfo.processInfo.environment["RS_MEASURE"] == "1",
            "Mess-/Sweep-Test — nur mit RS_MEASURE=1 (Laufzeit, Issue #52)",
            file: file, line: line)
    }
}

/// Spült die Ausgabe nach einer Messzeile, damit die Tabelle auch bei einem Absturz
/// im Log steht. `nil` statt `stdout`: das ist unter Linux eine veränderliche
/// globale Variable, die Swift 6 nicht zulässt.
func flushStdout() {
    fflush(nil)
}

/// Wächter über die Konvention. Liest die Testquellen als Text, weil es Reflexion
/// über Testmethoden nur unter Darwin gibt.
final class MeasurementGateTests: XCTestCase {
    func testDiagnosticSuffixAndGateAgreeInEveryTestFile() throws {
        var offenders: [String] = []
        for (file, source) in try testSources() {
            for (name, body) in SourceProbe(source).testMethods() {
                let named = name.hasSuffix("Diagnostic")
                let gated = gatesOnMeasurement(body)
                if named && !gated {
                    offenders.append("\(file): \(name) heißt „…Diagnostic“, ruft aber "
                        + "kein wirksames `try skipUnlessMeasuring()` als eigene Anweisung "
                        + "am Zeilenanfang — der Messlauf hinge in der Pflichtsuite. "
                        + "Nicht wirksam: `try?`, auskommentiert, in einer Zeichenkette, "
                        + "geschachtelt in `if`/`XCTAssertNoThrow`")
                } else if !named && gated {
                    offenders.append("\(file): \(name) ist gegatet, heißt aber nicht "
                        + "„…Diagnostic“ — ein echter Wächter würde hier still übersprungen")
                }
            }
        }
        XCTAssertEqual(offenders, [], "Konvention verletzt:\n" + offenders.joined(separator: "\n"))
    }

    /// Gegenprobe zur Selbstprüfung oben: Der Scanner muss überhaupt etwas
    /// finden. Ein fehlgeschlagener Datei-Zugriff (Package woanders ausgecheckt)
    /// hätte sonst dasselbe Ergebnis wie „alles sauber".
    func testScannerSeesTheSuite() throws {
        let sources = try testSources()
        XCTAssertGreaterThan(sources.count, 10, "Testquellen nicht gefunden")
        let methods = sources.flatMap { SourceProbe($0.source).testMethods() }
        XCTAssertGreaterThan(methods.count, 100, "Testmethoden nicht erkannt")
        XCTAssertTrue(methods.contains { $0.name.hasSuffix("Diagnostic") },
                      "kein einziger Messlauf erkannt — Scanner oder Konvention kaputt")
    }

    /// Gegenprobe zum Erkenner unten: Schreibweisen, die WIE ein Gate aussehen und
    /// keins sind, müssen als „ungegatet“ durchfallen; wirksame Varianten der
    /// Schreibweise dagegen müssen zählen. Ohne diesen Test wäre die Verschärfung
    /// selbst ungeprüft — der alte `contains`-Scanner hätte jede der Zeilen hier
    /// als Gate gezählt.
    func testOnlyAnEffectiveGateCallCounts() {
        XCTAssertTrue(gatesOnMeasurement("        try skipUnlessMeasuring()\n"))
        XCTAssertTrue(gatesOnMeasurement("        try skipUnlessMeasuring() // Messlauf\n"))
        XCTAssertTrue(gatesOnMeasurement("        try  skipUnlessMeasuring ()\n"),
                      "Leerraum ändert die Wirkung nicht")
        XCTAssertTrue(gatesOnMeasurement(
            "        try skipUnlessMeasuring(file: #filePath, line: #line)\n"),
                      "die Argumente haben Defaults, explizit ist genauso wirksam")
        XCTAssertFalse(gatesOnMeasurement("        try? skipUnlessMeasuring()\n"),
                       "`try?` verschluckt den geworfenen Skip — kein Gate")
        XCTAssertFalse(gatesOnMeasurement("        // try skipUnlessMeasuring()\n"),
                       "auskommentiert ist kein Gate")
        XCTAssertFalse(gatesOnMeasurement("        print(\"skipUnlessMeasuring()\")\n"),
                       "eine Zeichenkette ist kein Gate")
        XCTAssertFalse(gatesOnMeasurement("        print(\"try skipUnlessMeasuring()\")\n"),
                       "auch als vollständige Zeichenkette kein Gate")
    }

    /// Der Erkenner liest Zeichenketten und Kommentare als solche — beides hat
    /// eine Richtung, in die es schiefgeht, und beide sind hier gepinnt:
    ///
    /// - `//` INNERHALB einer Zeichenkette (jede URL) ist kein Kommentarbeginn.
    ///   Ein naives Abschneiden am ersten `//` würde ein danach stehendes Gate
    ///   verschlucken und den Messlauf fälschlich als ungegatet melden.
    /// - eine Gate-Zeile INNERHALB eines `"""`-Literals ist kein Aufruf. Sie
    ///   naiv zu zählen wäre der gefährlichere Fehler: ein ungegateter Messlauf
    ///   gälte als gegatet, also genau der False-Positive, den Issue #52 abstellt.
    func testStringsAndCommentsAreToldApart() {
        XCTAssertTrue(gatesOnMeasurement(
            "        let u = \"https://example.org\"\n        try skipUnlessMeasuring()\n"),
                      "`//` in einer URL beendet den Code nicht")
        XCTAssertFalse(gatesOnMeasurement(
            "        let s = \"\"\"\n        try skipUnlessMeasuring()\n        \"\"\"\n"),
                       "im mehrzeiligen Literal steht Text, kein Aufruf")
        XCTAssertTrue(gatesOnMeasurement(
            "        let s = \"\"\"\n        egal\n        \"\"\"\n        try skipUnlessMeasuring()\n"),
                      "nach dem Literal zählt der Aufruf wieder")
    }

    // MARK: - Hilfen

    /// Ruft dieser Methodenkörper das Gate WIRKSAM auf? Nur als eigene Anweisung am
    /// Zeilenanfang: `try?` verschluckt den geworfenen Skip, und in einem Kommentar,
    /// einer Zeichenkette oder einem `if` wirkt der Aufruf nicht (verlässlich).
    private func gatesOnMeasurement(_ body: String) -> Bool {
        SourceProbe(body).codeLinesWithoutStrings.contains { line in
            line.trimmingCharacters(in: .whitespaces)
                .range(of: #"^try\s+skipUnlessMeasuring\s*\([^()]*\)$"#,
                       options: .regularExpression) != nil
        }
    }

    /// Alle `*.swift` neben dieser Datei. `#filePath` zeigt auf die Quelle, nicht
    /// auf das Build-Verzeichnis — der Ordner ist damit direkt der Testbaum.
    ///
    /// Diese Datei selbst ist ausgenommen: ihre Prüf-Methoden führen den
    /// Gate-Aufruf absichtlich in allen Schreibweisen als Zeichenkette
    /// (`testOnlyAnEffectiveGateCallCounts`). Sie ist der Scanner, sie kann sich
    /// nicht selbst prüfen.
    private func testSources() throws -> [(file: String, source: String)] {
        let own = URL(fileURLWithPath: #filePath).lastPathComponent
        let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        let names = try XCTUnwrap(try? FileManager.default.contentsOfDirectory(atPath: dir.path),
                                  "Testquellen unter \(dir.path) nicht lesbar")
        return try names.filter { $0.hasSuffix(".swift") && $0 != own }.sorted().map {
            ($0, try String(contentsOf: dir.appendingPathComponent($0), encoding: .utf8))
        }
    }

}
