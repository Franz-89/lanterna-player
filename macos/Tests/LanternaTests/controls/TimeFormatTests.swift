import XCTest
@testable import Lanterna

final class TimeFormatTests: XCTestCase {
    func testMinutesAndSeconds() {
        XCTAssertEqual(TimeFormat.clock(0), "0:00")
        XCTAssertEqual(TimeFormat.clock(5.9), "0:05")
        XCTAssertEqual(TimeFormat.clock(65), "1:05")
        XCTAssertEqual(TimeFormat.clock(3599), "59:59")
    }

    func testHours() {
        XCTAssertEqual(TimeFormat.clock(3600), "1:00:00")
        XCTAssertEqual(TimeFormat.clock(3725), "1:02:05")
        XCTAssertEqual(TimeFormat.clock(36000), "10:00:00")
    }

    func testInvalidValuesShowZero() {
        XCTAssertEqual(TimeFormat.clock(-3), "0:00")
        XCTAssertEqual(TimeFormat.clock(.nan), "0:00")
        XCTAssertEqual(TimeFormat.clock(.infinity), "0:00")
    }
}

final class GeometryTests: XCTestCase {
    func testFitsVideoToFractionOfArea() {
        let size = Geometry.fittedContentSize(video: NSSize(width: 1920, height: 1080), in: NSSize(width: 1000, height: 1000), fraction: 0.7)
        XCTAssertEqual(size.width, 700)
        XCTAssertEqual(size.height, 394)
    }

    func testTallVideoIsLimitedByHeight() {
        let size = Geometry.fittedContentSize(video: NSSize(width: 1000, height: 2000), in: NSSize(width: 1000, height: 1000), fraction: 0.5)
        XCTAssertEqual(size.height, 500)
        XCTAssertEqual(size.width, 250)
    }

    func testUnknownVideoReturnsArea() {
        let area = NSSize(width: 800, height: 600)
        XCTAssertEqual(Geometry.fittedContentSize(video: .zero, in: area, fraction: 0.7), area)
    }

    func testArguments() {
        XCTAssertTrue(Geometry.parseArguments(["Lanterna"]).files.isEmpty)
        let parsed = Geometry.parseArguments(["Lanterna", "-psn_0_1", "a.mp4", "--measure"])
        XCTAssertEqual(parsed.files, ["a.mp4"])
        XCTAssertTrue(parsed.measure)
        XCTAssertFalse(Geometry.parseArguments(["Lanterna", "b.mkv"]).measure)
    }

    func testSeveralFilesMakeAPlaylist() {
        let parsed = Geometry.parseArguments(["Lanterna", "a.mkv", "--measure", "b.mkv", "-AppleLanguages", "(it)", "c.mkv"])
        XCTAssertEqual(parsed.files, ["a.mkv", "b.mkv", "c.mkv"])
    }

    func testSystemOptionValuesAreNotTheFile() {
        XCTAssertTrue(Geometry.parseArguments(["Lanterna", "-AppleLanguages", "(it)"]).files.isEmpty)
        XCTAssertTrue(Geometry.parseArguments(["Lanterna", "-NSDocumentRevisionsDebugMode", "YES"]).files.isEmpty)
        XCTAssertEqual(Geometry.parseArguments(["Lanterna", "-AppleLanguages", "(it)", "a.mp4"]).files, ["a.mp4"])
    }
}

final class RemainingTimeTests: XCTestCase {
    func testRemainingUsesTrueMinus() {
        XCTAssertEqual(TimeFormat.remaining(duration: 120, position: 30), "\u{2212}1:30")
        XCTAssertEqual(TimeFormat.remaining(duration: 3725, position: 0), "\u{2212}1:02:05")
    }

    func testRemainingNeverGoesNegative() {
        XCTAssertEqual(TimeFormat.remaining(duration: 10, position: 12), "\u{2212}0:00")
    }
}
