import XCTest
@testable import SimPerf

/// `simperf` darf nichts still übergehen: Der Lauf mäße sonst etwas anderes, als der Aufruf sagt.
final class SimPerfArgumentsTests: XCTestCase {
    private func parse(_ line: String) throws -> Arguments {
        try Arguments(line.split(separator: " ").map(String.init))
    }

    func testUnreadableArgumentsAreErrors() {
        for line in ["--dt 0,2", "--dt nan", "--dt inf", "--dt", "--dt --hash", "--steps 3O", "--stpes 5",
                     "--repeat 0", "--seed -1", "--n 832.5 --world 130", "5", "--n 1 --world 130", "--n 832 --world 0",
                     "--steps 0", "--dt 0"] {
            XCTAssertThrowsError(try parse(line), line)
        }
    }

    func testReadableArgumentsArrive() throws {
        XCTAssertEqual(try parse("--hash --steps 0").steps, 0)
        let plain = try parse("")
        XCTAssertNil(plain.n)
        XCTAssertNil(plain.world)
        XCTAssertEqual(plain.seed, 1337)
        XCTAssertEqual([plain.warmup, plain.steps, plain.repeats], [100, 30, 1])
        XCTAssertEqual([plain.warmupDt, plain.dt], [100, 100])
        XCTAssertFalse(plain.hash || plain.noProfile || plain.noAvalanche)

        let all = try parse("--hash --n 832 --world 130 --seed 7 --warmup 0 --warmup-dt 50 --dt 0.2 --steps 200 "
                            + "--repeat 3 --no-profile --no-avalanche")
        XCTAssertEqual(all.n, 832)
        XCTAssertEqual(all.world, 130)
        XCTAssertEqual(all.seed, 7)
        XCTAssertEqual([all.warmup, all.steps, all.repeats], [0, 200, 3])
        XCTAssertEqual([all.warmupDt, all.dt], [50, 0.2])
        XCTAssertTrue(all.hash && all.noProfile && all.noAvalanche)
    }
}
