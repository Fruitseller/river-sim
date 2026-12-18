import XCTest

/// Pins für die geteilte Quelltext-Probe (Issue #83).
///
/// Jede Sprache hat genau die Fallen, die vorher ein Wächter je eigenständig
/// (und je anders) behandelt hat: Kommentar-Marker INNERHALB einer Zeichenkette
/// sind kein Kommentar, eine Code-Zeile INNERHALB eines Literals ist kein Code.
/// Beide Richtungen sind hier je Sprache gepinnt — die MeasurementGate-Tests
/// pinnen zusätzlich die Gate-Semantik, die auf dieser Probe aufsetzt.
final class SourceProbeTests: XCTestCase {

    // MARK: Swift

    func testProbeSwiftStripsLineCommentsButKeepsStrings() {
        let probe = SourceProbe("let u = \"https://x\" // Kommentar", language: .swift)
        XCTAssertEqual(probe.code, "let u = \"https://x\" ",
                       "`//` in einer URL beendet den Code nicht; die Zeichenkette bleibt")
        XCTAssertEqual(probe.codeWithoutStrings, "let u =  ",
                       "die String-lose Sicht lässt auch die Anführungszeichen weg")
    }

    func testProbeSwiftMultilineLiteralIsNoCodeButKeepsItsLines() {
        let source = "let s = \"\"\"\nzeile im literal\n\"\"\"\nlet b = 2"
        let probe = SourceProbe(source, language: .swift)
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
        let probe = SourceProbe(source, language: .swift)
        XCTAssertFalse(probe.codeWithoutStrings.contains("nach"),
                       "ein mit ungerader Backslash-Zahl maskiertes `\"\"\"` bleibt im Literal")
        XCTAssertTrue(probe.codeWithoutStrings.contains("let after = 1"),
                      "erst der unmaskierte Multiline-Trenner beendet das Literal")
    }

    func testProbeSwiftStripsNestedBlockComments() {
        let probe = SourceProbe("a /* x /* y */ z */ b", language: .swift)
        XCTAssertEqual(probe.code, "a  b",
                       "Swift-Blockkommentare schachteln; erst das äußere `*/` beendet")
    }

    func testProbeSwiftEscapedQuoteDoesNotEndTheString() {
        let probe = SourceProbe(#"let s = "a\"b // c" + d"#, language: .swift)
        XCTAssertTrue(probe.code.hasSuffix(" + d"),
                      "das maskierte Anführungszeichen beendet die Zeichenkette nicht")
        XCTAssertFalse(probe.codeWithoutStrings.contains("// c"),
                       "der Kommentar-Marker im String bleibt String")
    }

    // MARK: GDScript

    func testProbeGDScriptStripsHashCommentsButKeepsStrings() {
        let probe = SourceProbe("push_error(\"x # y\") # weg", language: .gdscript)
        XCTAssertEqual(probe.code, "push_error(\"x # y\") ",
                       "`#` in einer Zeichenkette ist kein Kommentar")
    }

    func testProbeGDScriptKnowsSingleQuotedStrings() {
        let probe = SourceProbe("var a = 'x # y' # weg", language: .gdscript)
        XCTAssertEqual(probe.code, "var a = 'x # y' ")
    }

    func testProbeGDScriptTripleQuotedLiteralIsNoCode() {
        let source = "var s = \"\"\"\nconst DBG_FAKE := 9\n\"\"\"\nconst DBG_REAL := 1"
        let probe = SourceProbe(source, language: .gdscript)
        XCTAssertFalse(probe.codeWithoutStrings.contains("DBG_FAKE"))
        XCTAssertTrue(probe.codeWithoutStrings.contains("DBG_REAL"))
    }

    // MARK: gdshader

    func testProbeShaderStripsBothCommentForms() {
        let probe = SourceProbe("float a = 0.5; // x\nfloat b /* mitte */ = 1.0;",
                                language: .gdshader)
        XCTAssertEqual(probe.code, "float a = 0.5; \nfloat b  = 1.0;")
    }

    func testProbeShaderHasNoStringsOutsideDirectives() {
        // GLSL kennt keine Zeichenketten: ein `"` ist ein gewöhnliches Zeichen
        // und darf keinen String-Modus öffnen, der den Rest der Datei schluckt.
        let probe = SourceProbe("a \" b // weg\nc", language: .gdshader)
        XCTAssertEqual(probe.code, "a \" b \nc")
    }

    func testProbeShaderKeepsIncludePathsOnDirectiveLines() {
        // Issue #281: das `//` in `res://` ist kein Kommentar.
        let source = "shader_type spatial;\n#include \"res://shaders/a.gdshaderinc\" // weg\n"
            + "  #include \"res://shaders/b.gdshaderinc\"\nfloat x; // weg"
        let probe = SourceProbe(source, language: .gdshader)
        XCTAssertEqual(probe.code, "shader_type spatial;\n#include \"res://shaders/a.gdshaderinc\" \n"
                       + "  #include \"res://shaders/b.gdshaderinc\"\nfloat x; ")
        XCTAssertEqual(probe.codeWithoutStrings, "shader_type spatial;\n#include  \n  #include \nfloat x; ",
                       "die String-lose Sicht lässt den Pfad samt Anführungszeichen weg")
    }

    func testProbeShaderCommentedOutIncludeIsNoCode() {
        let source = "// #include \"res://shaders/a.gdshaderinc\"\n"
            + "/* #include \"res://shaders/b.gdshaderinc\" */\n"
            + "/*\n#include \"res://shaders/c.gdshaderinc\"\n*/\n"
            + "#include \"res://shaders/d.gdshaderinc\"\n"
        let probe = SourceProbe(source, language: .gdshader)
        XCTAssertFalse(probe.contains("a.gdshaderinc"), "auskommentiert: kein Vertrag")
        XCTAssertFalse(probe.contains("b.gdshaderinc"), "im Blockkommentar: kein Vertrag")
        XCTAssertFalse(probe.contains("c.gdshaderinc"), "eigene Zeile im Blockkommentar: kein Vertrag")
        XCTAssertTrue(probe.contains("\n#include \"res://shaders/d.gdshaderinc\"\n"))
    }

    func testProbeShaderUnterminatedDirectiveStringEndsAtTheLineEnd() {
        let probe = SourceProbe("#include \"res://offen\nfloat x; // weg", language: .gdshader)
        XCTAssertEqual(probe.code, "#include \"res://offen\nfloat x; ",
                       "ein fehlendes Schlusszeichen schluckt nicht die Datei")
    }

    func testProbeShaderBlockCommentsDoNotNest() {
        // GLSL schachtelt nicht: das erste `*/` schließt (Issue #281).
        let probe = SourceProbe("a /* x /* y */ code */ b", language: .gdshader)
        XCTAssertEqual(probe.code, "a  code */ b")
        XCTAssertEqual(SourceProbe("/* a /* b */ code", language: .gdshader).code, " code",
                       "ein `/*` im Kommentar darf den Code danach nicht mitnehmen")
    }

    // MARK: Abfragen laufen auf der Code-Sicht

    func testProbeQueriesIgnoreCommentedOutSource() throws {
        let source = "# const DBG_ALT := 0\nconst DBG_MIN := 0\nconst DBG_MAX := 1"
        let probe = SourceProbe(source, language: .gdscript)
        XCTAssertEqual(try probe.pairs(pattern: "const (DBG_[A-Z_]+) := ([0-9]+)").map(\.0),
                       ["DBG_MIN", "DBG_MAX"],
                       "eine auskommentierte Zeile ist kein Vertrag")
        XCTAssertEqual(try probe.integers(pattern: "const DBG_[A-Z_]+ := ([0-9]+)"), [0, 1])
        XCTAssertFalse(probe.contains("DBG_ALT"))
        XCTAssertEqual(probe.count(of: "const DBG_"), 2)
    }

    func testProbeCountIsNonOverlapping() {
        let probe = SourceProbe("aaa", language: .swift)
        XCTAssertEqual(probe.count(of: "aa"), 1)
        XCTAssertEqual(probe.count(of: ""), 0)
    }

    func testProbeIdentifierCountIgnoresPrefixHits() {
        // Review zu #105: `count(of:)` zählt Substrings — ein längerer Name
        // mit gleichem Präfix erfüllte damit still den Vertrag des kürzeren.
        let probe = SourceProbe("water_lo water_lo_scaled x_water_lo water_lo",
                                language: .gdshader)
        XCTAssertEqual(probe.count(of: "water_lo"), 4)
        XCTAssertEqual(probe.count(ofIdentifier: "water_lo"), 2)
        XCTAssertEqual(probe.count(ofIdentifier: ""), 0)
    }

    func testProbeCapturesKeepOccurrenceOrder() throws {
        let probe = SourceProbe("\"mode\": 0\n\"mode\": 1\n\"mode\": 2", language: .gdscript)
        XCTAssertEqual(try probe.integers(pattern: "\"mode\": ([0-9]+)"), [0, 1, 2],
                       "die Reihenfolge IST der Vertrag (Werkzeug-Tabelle)")
    }

    func testProbeEscapedLineEndKeepsTheLineCount() {
        // `\` am Zeilenende eines `"""`-Literals ist eine Zeilenfortsetzung —
        // die Zeile muss auch in der String-losen Sicht gezählt werden, sonst
        // verrutschen zeilen-verankerte Abfragen.
        let source = "let s = \"\"\"\na\\\nb\n\"\"\"\nx()"
        let probe = SourceProbe(source, language: .swift)
        XCTAssertEqual(probe.codeWithoutStrings.components(separatedBy: "\n").count,
                       source.components(separatedBy: "\n").count)
    }

    func testProbeRefusesOrderQueriesOnAJoinedSource() throws {
        // Über mehrere Dateien gefügt (RepoSource.extensionSources) ist jede
        // Vorkommens-Reihenfolge alphabetischer Sortier-Zufall — kein Vertrag.
        let joined = SourceProbe("let a = 1", language: .swift,
                                 joinedFromMultipleFiles: true)
        XCTAssertTrue(joined.contains("let a"),
                      "reihenfolge-unabhängige Abfragen bleiben erlaubt")
        XCTAssertThrowsError(try joined.captures(pattern: "let ([a-z]+)"))
        XCTAssertThrowsError(try joined.pairs(pattern: "let ([a-z]+) = ([0-9]+)"))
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
        let methods = SourceProbe(source, language: .swift).testMethods()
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
        let methods = SourceProbe(source, language: .swift).testMethods()
        XCTAssertEqual(methods.map(\.name), ["testEcht"])
        XCTAssertTrue(methods[0].body.contains("run()"))
    }

    /// `swiftMethods()` zerlegt AUCH fremden Quelltext in Methoden — der
    /// #93-Wächter fragt damit je `@Callable`-Methode der Brücke nach ihrer
    /// Invalidierung. Geprüft: Attribute und Modifikatoren öffnen eine Methode,
    /// eine gewöhnliche Zeile mit dem Teilwort `func` nicht.
    func testProbeSwiftMethodsSeeAttributedAndModifiedDeclarations() {
        let source = """
        final class Bridge {
            @Callable func generate(seed: Int) {
                erste()
            }
            private static func helfer() -> Int {
                let myfunc (x) = 1
                zweite()
            }
                func zuTiefEingerückt() {}
        }
        """
        let methods = SourceProbe(source, language: .swift).swiftMethods()
        XCTAssertEqual(methods.map(\.name), ["generate", "helfer"])
        XCTAssertTrue(methods[0].body.contains("erste()"))
        XCTAssertFalse(methods[0].body.contains("zweite()"),
                       "die nächste Deklaration schließt den Körper")
        XCTAssertTrue(methods[1].body.contains("zuTiefEingerückt"),
                      "tiefer eingerückte `func`-Zeilen zählen nicht als Methode")
    }
}
