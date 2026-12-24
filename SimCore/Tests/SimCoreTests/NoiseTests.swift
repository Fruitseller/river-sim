import XCTest
@testable import SimCore

/// Tests für den Pseudozufallsgenerator `Mulberry32` und `SimplexNoise` (`Noise.swift`).
final class NoiseTests: XCTestCase {

    /// Bekannte Antworten der veröffentlichten mulberry32-Fassung (JavaScript und
    /// Python nachgerechnet): 32-Bit-Ausgabe, geteilt durch 2³². Eine andere Folge
    /// erzeugt aus jedem Seed eine andere Welt.
    func testMulberry32KnownAnswers() {
        let known: [(seed: UInt32, outputs: [Double])] = [
            (0, [1_144_304_738, 1_416_247, 958_946_056]),
            (42, [2_581_720_956, 1_925_393_290, 3_661_312_704, 2_876_485_805, 750_819_978]),
            (.max, [3_850_105_811, 813_802_916, 3_073_704_848]), // Zähler läuft über
        ]
        for (seed, outputs) in known {
            var rng = Mulberry32(seed: seed)
            for out in outputs { XCTAssertEqual(rng.next() * 4_294_967_296, out, "Seed \(seed)") }
        }
    }

    /// fBm und ridged müssen im Intervall [0, 1] liegen.
    func testSimplexNoiseRange() {
        let noise = SimplexNoise(seed: 1234)

        for j in 0..<10 {
            for i in 0..<10 {
                let x = Double(i) * 0.1
                let y = Double(j) * 0.1
                let v = noise.value(x, y)
                XCTAssertGreaterThanOrEqual(v, -1.5)
                XCTAssertLessThanOrEqual(v, 1.5)

                let fbm = noise.fbm01(x, y, octaves: 4)
                XCTAssertGreaterThanOrEqual(fbm, 0.0)
                XCTAssertLessThanOrEqual(fbm, 1.0)

                let ridged = noise.ridged01(x, y, octaves: 4)
                XCTAssertGreaterThanOrEqual(ridged, 0.0)
                XCTAssertLessThanOrEqual(ridged, 1.0)
            }
        }
    }

    /// Nicht-endliche (NaN, ±inf) oder extrem große Koordinaten dürfen nicht
    /// zu Speicherzugriffsfehlern oder Int-Konvertierungsabbrüchen führen,
    /// sondern werden sicher auf 0 gefaltet.
    func testSimplexNoiseNonFiniteAndOutOfBoundsSafety() {
        let noise = SimplexNoise(seed: 999)

        XCTAssertEqual(noise.value(Double.nan, 0.0), 0.0)
        XCTAssertEqual(noise.value(0.0, Double.nan), 0.0)
        XCTAssertEqual(noise.value(Double.infinity, 0.0), 0.0)
        XCTAssertEqual(noise.value(0.0, -Double.infinity), 0.0)
        XCTAssertEqual(noise.value(Double.nan, Double.infinity), 0.0)

        // Extrem große Koordinaten jenseits des Definitionsbereichs
        XCTAssertEqual(noise.value(1e12, 0.0), 0.0)
        XCTAssertEqual(noise.value(0.0, -1e12), 0.0)

        // Auch über fBm01 müssen NaN-Koordinaten sicher zu neutralem Wert führen
        let fbmNan = noise.fbm01(Double.nan, 0.0, octaves: 4)
        XCTAssertEqual(fbmNan, 0.5)

        let fbmInf = noise.fbm01(0.0, Double.infinity, octaves: 4)
        XCTAssertEqual(fbmInf, 0.5)
    }

    /// Nicht-positive Oktaven (octaves <= 0) oder nicht-endliche Parameter
    /// dürfen keine Division durch Null (0/0 = NaN) auslösen.
    func testFractalNoiseWithNonPositiveOctavesAndNonFiniteParams() {
        let noise = SimplexNoise(seed: 555)

        // fbm01 liefert bei octaves <= 0 defensiv den neutralen Mittelwert 0.5
        XCTAssertEqual(noise.fbm01(1.0, 2.0, octaves: 0), 0.5)
        XCTAssertEqual(noise.fbm01(1.0, 2.0, octaves: -3), 0.5)

        // ridged01 liefert bei octaves <= 0 oder ungültigen Parametern defensiv 0.0
        XCTAssertEqual(noise.ridged01(1.0, 2.0, octaves: 0), 0.0)
        XCTAssertEqual(noise.ridged01(1.0, 2.0, octaves: -2), 0.0)
        XCTAssertEqual(noise.ridged01(1.0, 2.0, octaves: 3, lacunarity: Double.nan), 0.0)
        XCTAssertEqual(noise.ridged01(1.0, 2.0, octaves: 3, gain: Double.infinity), 0.0)
        // Negative gain-Werte können norm auf <= 0 drücken; guard norm > 0 fängt dies defensiv ab
        XCTAssertEqual(noise.ridged01(1.0, 2.0, octaves: 2, gain: -1.0), 0.0)
    }
}
