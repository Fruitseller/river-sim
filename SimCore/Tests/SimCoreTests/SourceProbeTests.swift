import XCTest

/// Pins für die geteilte Quelltext-Probe (Issue #83).
///
/// Kommentar-Marker INNERHALB einer Zeichenkette sind kein Kommentar, eine
/// Code-Zeile INNERHALB eines Literals ist kein Code. Die MeasurementGate-Tests
/// pinnen zusätzlich die Gate-Semantik, die auf dieser Probe aufsetzt.
final class SourceProbeTests: XCTestCase {

    // MARK: Lexer

    func testProbeSwiftStripsLineCommentsButKeepsStrings() {
        let probe = SourceProbe("let u = \"https://x\" // Kommentar")
        XCTAssertEqual(probe.code, "let u = \"https://x\" ",
                       "`//` in einer URL beendet den Code nicht; die Zeichenkette bleibt")
        XCTAssertEqual(probe.codeWithoutStrings, "let u =  ",
                       "die String-lose Sicht lässt auch die Anführungszeichen weg")
    }

    func testProbeSwiftMultilineLiteralIsNoCodeButKeepsItsLines() {
        let source = "let s = \"\"\"\nzeile im literal\n\"\"\"\nlet b = 2"
        let probe = SourceProbe(source)
        XCTAssertEqual(probe.codeWithoutStrings.components(separatedBy: "\n").count, 4,
                       "die Zeilenstruktur bleibt erhalten (zeilen-verankerte Abfragen)")
        XCTAssertFalse(probe.codeWithoutStrings.contains("zeile im literal"))
        XCTAssertTrue(probe.codeWithoutStrings.contains("let b = 2"),
                      "nach dem Literal zählt der Code wieder")
        XCTAssertTrue(probe.code.contains("zeile im literal"),
                      "die Code-Sicht behält Literal-Inhalte (Verträge matchen Strings)")
    }

    func testProbeSwiftEscapedMultilineDelimiterDoesNotEndTheLiteral() {
        let escapedDelimiter = "\\" + "\"\"\""
        let source = "let s = \"\"\"\nvor " + escapedDelimiter
            + "\nnach\n\"\"\"\nlet after = 1"
        let probe = SourceProbe(source)
        XCTAssertFalse(probe.codeWithoutStrings.contains("nach"),
                       "ein mit ungerader Backslash-Zahl maskiertes `\"\"\"` bleibt im Literal")
        XCTAssertTrue(probe.codeWithoutStrings.contains("let after = 1"),
                      "erst der unmaskierte Multiline-Trenner beendet das Literal")
    }

    func testProbeSwiftStripsNestedBlockComments() {
        let probe = SourceProbe("a /* x /* y */ z */ b")
        XCTAssertEqual(probe.code, "a  b",
                       "Swift-Blockkommentare schachteln; erst das äußere `*/` beendet")
    }

    func testProbeSwiftEscapedQuoteDoesNotEndTheString() {
        let probe = SourceProbe(#"let s = "a\"b // c" + d"#)
        XCTAssertTrue(probe.code.hasSuffix(" + d"),
                      "das maskierte Anführungszeichen beendet die Zeichenkette nicht")
        XCTAssertFalse(probe.codeWithoutStrings.contains("// c"),
                       "der Kommentar-Marker im String bleibt String")
    }

    // MARK: Abfragen laufen auf der Code-Sicht

    func testProbeQueriesIgnoreCommentedOutSource() throws {
        let probe = SourceProbe("// let alt = 0\nlet min = 0\n/* let weg = 2 */\nlet max = 1")
        XCTAssertEqual(try probe.captures(pattern: "let ([a-z]+) ="), ["min", "max"],
                       "eine auskommentierte Zeile ist kein Vertrag; die Reihenfolge bleibt")
        XCTAssertFalse(probe.contains("let alt"))
        XCTAssertEqual(probe.count(of: "let "), 2)
    }

    func testProbeCapturesRejectsPatternWithoutGroup() {
        XCTAssertThrowsError(try SourceProbe("let min = 0").captures(pattern: "let [a-z]+")) {
            XCTAssertTrue($0 is SourceProbe.MissingCaptureGroup, "\($0)")
        }
    }

    func testProbeCountIsNonOverlapping() {
        let probe = SourceProbe("aaa")
        XCTAssertEqual(probe.count(of: "aa"), 1)
        XCTAssertEqual(probe.count(of: ""), 0)
    }

    func testProbeIdentifierCountIgnoresPrefixHits() {
        // Review zu #105: `count(of:)` zählt Substrings — ein längerer Name
        // mit gleichem Präfix erfüllte damit still den Vertrag des kürzeren.
        let probe = SourceProbe("Terrain TerrainState myTerrain Terrain")
        XCTAssertEqual(probe.count(of: "Terrain"), 4)
        XCTAssertEqual(probe.count(ofIdentifier: "Terrain"), 2)
        XCTAssertEqual(probe.count(ofIdentifier: ""), 0)
    }

    func testProbeEscapedLineEndKeepsTheLineCount() {
        // `\` am Zeilenende eines `"""`-Literals ist eine Zeilenfortsetzung —
        // die Zeile muss auch in der String-losen Sicht gezählt werden, sonst
        // verrutschen zeilen-verankerte Abfragen.
        let source = "let s = \"\"\"\na\\\nb\n\"\"\"\nx()"
        let probe = SourceProbe(source)
        XCTAssertEqual(probe.codeWithoutStrings.components(separatedBy: "\n").count,
                       source.components(separatedBy: "\n").count)
    }

    // MARK: Testmethoden-Zerlegung (Swift, für das Mess-Gate)

    func testProbeSplitsTestMethodsAndClosesThemAtTheNextFunc() {
        let source = """
        final class T: XCTestCase {
            func testEins() {
                körperEins()
            }
            private func helfer() {
                keinTest()
            }
            func testZwei() throws {
                körperZwei()
            }
        }
        """
        let methods = SourceProbe(source).testMethods()
        XCTAssertEqual(methods.map(\.name), ["testEins", "testZwei"])
        XCTAssertTrue(methods[0].body.contains("körperEins"))
        XCTAssertFalse(methods[0].body.contains("keinTest"),
                       "die nächste `func`-Zeile schließt den Körper")
        XCTAssertTrue(methods[1].body.contains("körperZwei"))
    }

    func testProbeTestMethodsIgnoreCommentsAndLiterals() {
        let source = #"""
        final class T: XCTestCase {
            // func testKommentar() {}
            let text = """
            func testLiteral() {}
            """
            func testEcht() {
                run()
                // func helferImKommentar() {}
            }
        }
        """#
        let methods = SourceProbe(source).testMethods()
        XCTAssertEqual(methods.map(\.name), ["testEcht"])
        XCTAssertTrue(methods[0].body.contains("run()"))
    }

    /// Attribute und Modifikatoren öffnen eine Methode, eine gewöhnliche Zeile
    /// mit dem Teilwort `func` nicht.
    func testProbeSwiftMethodsSeeAttributedAndModifiedDeclarations() {
        let source = """
        final class Bridge {
            @objc func generate(seed: Int) {
                erste()
            }
            private static func helfer() -> Int {
                let myfunc (x) = 1
                zweite()
            }
                func zuTiefEingerückt() {}
        }
        """
        let methods = SourceProbe(source).swiftMethods()
        XCTAssertEqual(methods.map(\.name), ["generate", "helfer"])
        XCTAssertTrue(methods[0].body.contains("erste()"))
        XCTAssertFalse(methods[0].body.contains("zweite()"),
                       "die nächste Deklaration schließt den Körper")
        XCTAssertTrue(methods[1].body.contains("zuTiefEingerückt"),
                      "tiefer eingerückte `func`-Zeilen zählen nicht als Methode")
    }
}
