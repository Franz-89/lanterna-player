import XCTest
@testable import Lanterna

final class HDRTests: XCTestCase {
    func testHDRCurves() {
        XCTAssertTrue(HDRPolicy.isHDR(gamma: "pq"))
        XCTAssertTrue(HDRPolicy.isHDR(gamma: "hlg"))
        XCTAssertFalse(HDRPolicy.isHDR(gamma: "bt.1886"))
        XCTAssertFalse(HDRPolicy.isHDR(gamma: "srgb"))
        XCTAssertFalse(HDRPolicy.isHDR(gamma: ""))
        XCTAssertFalse(HDRPolicy.isHDR(gamma: nil))
    }

    func testEDROnlyForHDROnAnEDRScreen() {
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 16), .edr(peakNits: 1600))
        XCTAssertEqual(HDRPolicy.output(gamma: "hlg", headroom: 2.5), .edr(peakNits: 250))
        // No EDR on the screen: mpv tone-maps to SDR as before.
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 1), .sdr)
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 0), .sdr)
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: .nan), .sdr)
        // SDR video stays SDR whatever the screen.
        XCTAssertEqual(HDRPolicy.output(gamma: "bt.1886", headroom: 16), .sdr)
        XCTAssertEqual(HDRPolicy.output(gamma: nil, headroom: 16), .sdr)
    }

    func testPeakIsAboveSDRWhiteAndWithinPQ() {
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 1.001), .edr(peakNits: 101))
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 500), .edr(peakNits: 10_000))
    }

    func testTheScreenToTellThePlayerFollowsTheEDROutput() throws {
        let screen = try XCTUnwrap(HDRPolicy.hdrScreen(headroom: 16, floatFormat: true))
        XCTAssertEqual(screen.whiteNits, 100)
        XCTAssertEqual(screen.peakNits, 1600)
        // The peak is the one `output` gives mpv for the same screen.
        XCTAssertEqual(HDRPolicy.output(gamma: "pq", headroom: 16), .edr(peakNits: Int(screen.peakNits)))
        XCTAssertEqual(try XCTUnwrap(HDRPolicy.hdrScreen(headroom: 500, floatFormat: true)).peakNits, 10_000)
        XCTAssertEqual(try XCTUnwrap(HDRPolicy.hdrScreen(headroom: 1.001, floatFormat: true)).peakNits, 101)
        // No headroom, or no float layer: no HDR screen.
        XCTAssertNil(HDRPolicy.hdrScreen(headroom: 1, floatFormat: true))
        XCTAssertNil(HDRPolicy.hdrScreen(headroom: 0, floatFormat: true))
        XCTAssertNil(HDRPolicy.hdrScreen(headroom: .nan, floatFormat: true))
        XCTAssertNil(HDRPolicy.hdrScreen(headroom: 16, floatFormat: false))
    }

    func testMpvOptions() {
        let edr = Dictionary(uniqueKeysWithValues: HDRPolicy.mpvOptions(.edr(peakNits: 1600)).map { ($0.key, $0.value) })
        XCTAssertEqual(edr, ["target-trc": "pq", "target-prim": "display-p3", "target-peak": "1600", "dither-depth": "no"])
        // SDR puts back mpv's defaults for exactly the options EDR changes.
        let sdr = HDRPolicy.mpvOptions(.sdr)
        XCTAssertEqual(Set(sdr.map(\.key)), Set(edr.keys))
        XCTAssertTrue(sdr.allSatisfy { $0.value == "auto" })
    }
}
