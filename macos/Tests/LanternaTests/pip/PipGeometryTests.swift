import XCTest
@testable import Lanterna

final class PipGeometryTests: XCTestCase {
    private let screen = CGRect(x: 0, y: 25, width: 1440, height: 875)

    func testSizeFollowsTheAspect() {
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: 16.0 / 9.0), CGSize(width: 400, height: 225))
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: 1), CGSize(width: 400, height: 400))
        // An unusable aspect falls back to 16:9.
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: 0), CGSize(width: 400, height: 225))
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: .nan), CGSize(width: 400, height: 225))
    }

    func testMinimumKeepsTheShape() {
        XCTAssertEqual(PipGeometry.minimumSize(aspect: 2), CGSize(width: 240, height: 120))
    }

    func testFirstOpeningSitsInTheBottomRightCorner() {
        let f = PipGeometry.cornerFrame(in: screen, aspect: 16.0 / 9.0)
        XCTAssertEqual(f.size, CGSize(width: 400, height: 225))
        XCTAssertEqual(f.maxX, screen.maxX - 16)
        XCTAssertEqual(f.minY, screen.minY + 16)
    }

    func testExtremeShapesAreClampedLikeOnTheOtherPlatforms() {
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: 0.05), CGSize(width: 400, height: 1600))
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: 100), CGSize(width: 400, height: 100))
        XCTAssertEqual(PipGeometry.size(width: 400, aspect: -2), CGSize(width: 400, height: 225))
    }

    func testATallVideoIsCappedAtEightyPercentOfTheScreenHeight() {
        let f = PipGeometry.cornerFrame(in: screen, aspect: 9.0 / 16.0)
        XCTAssertEqual(f.height, screen.height * 0.8)
        XCTAssertEqual(f.size, CGSize(width: 394, height: 700))
        XCTAssertTrue(screen.contains(f))
        // The narrowest shape: the minimum width wins over the cap, as on Windows and Linux, and the top edge stays on the screen.
        let thin = PipGeometry.cornerFrame(in: screen, aspect: 0.2)
        XCTAssertEqual(thin.width, Theme.pipMinW)
        XCTAssertEqual(thin.maxY, screen.maxY)
    }

    func testARefitIsCappedToo() {
        let frame = CGRect(x: 900, y: 40, width: 500, height: 281)
        let f = PipGeometry.refit(frame, aspect: 9.0 / 16.0, in: screen)
        XCTAssertEqual(f.height, 700)
        XCTAssertTrue(screen.contains(f))
    }

    func testRefitKeepsWidthAndBottomRight() {
        let frame = CGRect(x: 900, y: 40, width: 400, height: 225)
        let f = PipGeometry.refit(frame, aspect: 4.0 / 3.0, in: screen)
        XCTAssertEqual(f.width, 400)
        XCTAssertEqual(f.height, 300)
        XCTAssertEqual(f.maxX, frame.maxX)
        XCTAssertEqual(f.minY, frame.minY)
    }

    func testRefitNeverLeavesTheScreen() {
        let frame = CGRect(x: 1000, y: 800, width: 400, height: 90)
        let f = PipGeometry.refit(frame, aspect: 1, in: screen)
        XCTAssertTrue(screen.contains(f))
        XCTAssertEqual(f.size, CGSize(width: 400, height: 400))
    }

    func testAForcedAspectShapesTheWindowInsteadOfTheVideo() {
        let video = CGSize(width: 1920, height: 1080)
        XCTAssertEqual(PipGeometry.aspect(forced: nil, locked: true, video: video), 16.0 / 9.0)
        XCTAssertEqual(PipGeometry.aspect(forced: 4.0 / 3.0, locked: true, video: video), 4.0 / 3.0)
        XCTAssertEqual(PipGeometry.aspect(forced: nil, locked: true, video: CGSize(width: 100, height: 200)), 0.5)
        XCTAssertEqual(PipGeometry.aspect(forced: 1, locked: true, video: nil), 1)
    }

    func testA360VideoOrNoPictureKeepsSixteenByNine() {
        XCTAssertEqual(PipGeometry.aspect(forced: 4.0 / 3.0, locked: false, video: CGSize(width: 100, height: 200)), 16.0 / 9.0)
        XCTAssertEqual(PipGeometry.aspect(forced: nil, locked: true, video: nil), 16.0 / 9.0)
        XCTAssertEqual(PipGeometry.aspect(forced: nil, locked: true, video: CGSize(width: 100, height: 0)), 16.0 / 9.0)
    }

    func testRefitRaisesTooNarrowWindowsToTheMinimum() {
        let f = PipGeometry.refit(CGRect(x: 100, y: 100, width: 100, height: 56), aspect: 2, in: screen)
        XCTAssertEqual(f.width, 240)
    }

    func testReopeningUsesTheLastPlaceWhileItIsOnAScreen() {
        let last = CGRect(x: 100, y: 100, width: 320, height: 180)
        let f = PipGeometry.reopenFrame(last: last, aspect: 16.0 / 9.0, screens: [screen], fallback: screen)
        XCTAssertEqual(f, last)
        // The screen it was on is gone: back to the corner.
        let gone = PipGeometry.reopenFrame(last: CGRect(x: 5000, y: 100, width: 320, height: 180), aspect: 16.0 / 9.0, screens: [screen], fallback: screen)
        XCTAssertEqual(gone, PipGeometry.cornerFrame(in: screen, aspect: 16.0 / 9.0))
        let first = PipGeometry.reopenFrame(last: nil, aspect: 16.0 / 9.0, screens: [screen], fallback: screen)
        XCTAssertEqual(first, gone)
    }
}
