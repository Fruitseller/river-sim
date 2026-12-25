import Foundation
import XCTest

@testable import SimCore
@testable import SimRender

/// Wächter von `BackgroundJob`: `WorldSession.beginStep` rechnet den
/// Sim-Schritt auf einem eigenen Thread (`docs/perf-measurements.md` §L), in der
/// C-ABI `rsb_begin_step`. Das Spiel nutzt ihn nicht, sein Sim-Thread
/// (`crates/sim`) ruft `rsb_step`. Vertrag: ein
/// Job zur Zeit, Ergebnis genau einmal, `isReady` blockiert nie, `wait` macht
/// die Schreibzugriffe des Jobs sichtbar.
///
/// Abwarten, Ein-Schritt-zur-Zeit und Bit-Gleichheit im Hintergrund prüft
/// `WorldSessionTests` an der Sitzung.
final class BackgroundJobTests: XCTestCase {

    func testResultIsTakenExactlyOnce() {
        let job = BackgroundJob<Int>(label: "test.once")
        XCTAssertFalse(job.isPending)
        XCTAssertNil(job.take(), "Ohne Job gibt es nichts abzuholen")
        XCTAssertTrue(job.start { 42 })
        XCTAssertTrue(job.isPending)
        XCTAssertEqual(job.take(), 42)
        XCTAssertFalse(job.isPending, "Nach dem Abholen ist kein Job mehr unterwegs")
        XCTAssertNil(job.take())
    }

    /// Ein fertiges, nicht abgeholtes Ergebnis blockiert den nächsten Start:
    /// sonst ginge sein Frame verloren (und mit ihm ein Band-Bau, den der
    /// Render-Zustand schon für ausgeliefert hält).
    func testStartRefusesWhileAJobIsPending() {
        let job = BackgroundJob<Int>(label: "test.refuse")
        let gate = DispatchSemaphore(value: 0)
        XCTAssertTrue(job.start { gate.wait(); return 1 })
        XCTAssertFalse(job.start { 2 }, "Zweiter Start, während der erste rechnet")
        gate.signal()
        job.wait()
        XCTAssertTrue(job.isReady)
        XCTAssertFalse(job.start { 3 }, "Zweiter Start, während das Ergebnis liegt")
        XCTAssertEqual(job.take(), 1, "Das erste Ergebnis bleibt unberührt")
        XCTAssertTrue(job.start { 4 })
        XCTAssertEqual(job.take(), 4)
    }

    /// `isReady` ist zum Abfragen je Bild da (`rsb_step_ready`): sie darf nie auf
    /// einen rechnenden Job warten. Gezählt wird nur echtes Warten.
    func testReadinessNeverBlocksAndOnlyRealWaitsCount() {
        let job = BackgroundJob<Int>(label: "test.ready")
        job.wait()
        XCTAssertEqual(job.waits, 0, "Ohne Job wartet niemand")
        let gate = DispatchSemaphore(value: 0)
        XCTAssertTrue(job.start { gate.wait(); return 7 })
        for _ in 0..<100 {
            XCTAssertFalse(job.isReady, "Der Job ist am Tor blockiert")
        }
        XCTAssertEqual(job.waits, 0, "isReady hat gewartet")
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) { gate.signal() }
        job.wait()
        XCTAssertEqual(job.waits, 1)
        XCTAssertGreaterThan(job.waitedSeconds, 0.02, "Die Wartezeit wird gemessen")
        XCTAssertTrue(job.isReady)
        job.wait()
        XCTAssertEqual(job.waits, 1, "Auf einen fertigen Job wartet niemand")
        XCTAssertEqual(job.take(), 7)
    }

    /// Der Job läuft NICHT auf dem Aufrufer-Thread, und nach `wait` sieht der
    /// Aufrufer alles, was er geschrieben hat (Gruppe und Sperre sind die
    /// Barrieren; ohne sie wäre `terrain` nach dem Abholen ein Datenrennen).
    func testWaitPublishesTheJobsWrites() {
        final class Box { var values = [Int](repeating: 0, count: 4096); var thread = "" }
        let box = Box()
        let job = BackgroundJob<Void>(label: "test.publish")
        let caller = Thread.current
        XCTAssertTrue(job.start {
            box.thread = Thread.current == caller ? "caller" : "worker"
            usleep(20_000)
            for k in box.values.indices { box.values[k] = k * 3 }
        })
        job.wait()
        XCTAssertEqual(box.thread, "worker", "Der Job muss im Hintergrund laufen")
        XCTAssertTrue(box.values.enumerated().allSatisfy { $0.element == $0.offset * 3 })
        XCTAssertNotNil(job.take())
    }
}
