import XCTest

@testable import SimRender

/// Wächter für `byte01` (`SimRender/RenderSupport.swift`) — die eine
/// Umrechnung 0…1 → Byte, mit der jeder RGBA8-Render-Puffer endet
/// (Makrofarbe, Materialgewichte, Wasserfeld, dazu die geparkte Δ-Karte aus
/// `TerrainDiagnostics`, `ROADMAP.md` § Toter/geparkter Code).
///
/// Geprüft: jedes Byte belegt das halboffene Intervall `[b/255, (b+1)/255)`
/// (abschneiden, nicht runden), außerhalb von 0…1 klemmt sie, und sie ist TOTAL
/// (`UInt8(Double)` bricht bei NaN/±∞ ab).
///
/// Reine Rechen-Wächter, kein Terrain: sie laufen in Mikrosekunden und gehören
/// deshalb in die Pflichtsuite, nicht hinter `RS_MEASURE`.
final class RenderByteTests: XCTestCase {

    func testEveryByteCoversOneOf255Steps() {
        for b in 0..<255 {
            XCTAssertEqual(byte01((Double(b) + 0.001) / 255), UInt8(b), "Anfang der Stufe \(b)")
            XCTAssertEqual(byte01((Double(b) + 0.999) / 255), UInt8(b), "Ende der Stufe \(b)")
        }
        XCTAssertEqual(byte01(1), 255, "volle Deckung")
        for below in [-1e9, -1, -1e-12, 0] { XCTAssertEqual(byte01(below), 0, "\(below)") }
        for above in [1 + 1e-12, 2, 1e9] { XCTAssertEqual(byte01(above), 255, "\(above)") }
    }

    /// Totalität: nicht-endliche Werte müssen ein definiertes Byte liefern,
    /// statt den Prozess abzureißen. Ein Abbruch des Spiels wäre die
    /// schlechtere Antwort als ein sichtbar falsches Pixel. Eine Anzeige für
    /// ungültige Zahlen hat das Spiel nicht: Nur die geparkte
    /// `TerrainDiagnostics` zählt sie (`invalid`) und färbt sie magenta.
    func testByte01IsTotalForNonFiniteValues() {
        XCTAssertEqual(byte01(Double.nan), 0)
        XCTAssertEqual(byte01(Double.infinity), 255)
        XCTAssertEqual(byte01(-Double.infinity), 0)
    }
}
