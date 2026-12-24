import XCTest
@testable import Lanterna

final class WindowSizingTests: XCTestCase {
    private let minimum = NSSize(width: 320, height: 180)
    private let big = NSSize(width: 10_000, height: 10_000)

    func testScalesPerMode() {
        XCTAssertEqual(WindowSizing.scale(for: .half), 0.5)
        XCTAssertEqual(WindowSizing.scale(for: .original), 1)
        XCTAssertEqual(WindowSizing.scale(for: .double), 2)
        XCTAssertNil(WindowSizing.scale(for: .custom))
    }

    func testOriginalIsOneVideoPixelPerBackingPixel() {
        let video = NSSize(width: 1920, height: 1080)
        XCTAssertEqual(WindowSizing.contentSize(video: video, scale: 1, backing: 2, available: big, minimum: minimum), NSSize(width: 960, height: 540))
        XCTAssertEqual(WindowSizing.contentSize(video: video, scale: 1, backing: 1, available: big, minimum: minimum), video)
    }

    func testHalfAndDouble() {
        let video = NSSize(width: 1280, height: 720)
        XCTAssertEqual(WindowSizing.contentSize(video: video, scale: 0.5, backing: 2, available: big, minimum: minimum), NSSize(width: 320, height: 180))
        XCTAssertEqual(WindowSizing.contentSize(video: video, scale: 2, backing: 2, available: big, minimum: minimum), video)
        XCTAssertEqual(WindowSizing.contentSize(video: video, scale: 2, backing: 1, available: big, minimum: minimum), NSSize(width: 2560, height: 1440))
    }

    func testClampedToTheWorkAreaKeepingTheAspectRatio() {
        let video = NSSize(width: 3840, height: 2160)
        let size = WindowSizing.contentSize(video: video, scale: 1, backing: 1, available: NSSize(width: 1400, height: 800), minimum: minimum)
        XCTAssertEqual(size, NSSize(width: 1400, height: 788))
        // A shorter work area makes the height the limit.
        let wide = WindowSizing.contentSize(video: video, scale: 1, backing: 1, available: NSSize(width: 2000, height: 800), minimum: minimum)
        XCTAssertEqual(wide, NSSize(width: 1422, height: 800))
    }

    func testNeverBelowTheMinimum() {
        let size = WindowSizing.contentSize(video: NSSize(width: 160, height: 90), scale: 1, backing: 2, available: big, minimum: minimum)
        XCTAssertEqual(size, NSSize(width: 320, height: 180))
        // A tall video: the width limit is the one that binds.
        let tall = WindowSizing.contentSize(video: NSSize(width: 100, height: 400), scale: 0.5, backing: 2, available: big, minimum: minimum)
        XCTAssertEqual(tall, NSSize(width: 320, height: 1280))
    }

    func testTheWorkAreaWinsWhenTheMinimumCannotFit() {
        let size = WindowSizing.contentSize(video: NSSize(width: 100, height: 400), scale: 1, backing: 1, available: NSSize(width: 1000, height: 300), minimum: minimum)
        XCTAssertEqual(size, NSSize(width: 75, height: 300))
    }

    func testCentreIsKept() {
        let work = NSRect(x: 0, y: 0, width: 1600, height: 900)
        let frame = WindowSizing.frame(around: NSPoint(x: 800, y: 450), outer: NSSize(width: 400, height: 200), in: work)
        XCTAssertEqual(frame, NSRect(x: 600, y: 350, width: 400, height: 200))
    }

    func testMovedBackInsideTheWorkArea() {
        let work = NSRect(x: 0, y: 25, width: 1600, height: 875)
        let right = WindowSizing.frame(around: NSPoint(x: 1500, y: 500), outer: NSSize(width: 600, height: 300), in: work)
        XCTAssertEqual(right.maxX, 1600)
        XCTAssertEqual(right.midY, 500)
        let low = WindowSizing.frame(around: NSPoint(x: 800, y: 40), outer: NSSize(width: 600, height: 300), in: work)
        XCTAssertEqual(low.minY, 25)
        let left = WindowSizing.frame(around: NSPoint(x: 10, y: 500), outer: NSSize(width: 600, height: 300), in: work)
        XCTAssertEqual(left.minX, 0)
    }

    func testFirstLaunchCentresOnTheScreen() {
        // No saved position: the caller passes the work area's centre.
        let work = NSRect(x: 0, y: 25, width: 1600, height: 875)
        let frame = WindowSizing.frame(around: NSPoint(x: work.midX, y: work.midY), outer: NSSize(width: 960, height: 562), in: work)
        XCTAssertEqual(frame.midX, work.midX, accuracy: 0.5)
        XCTAssertEqual(frame.midY, work.midY, accuracy: 0.5)
    }

    func testAWindowBiggerThanTheWorkAreaStartsAtItsTopLeftCorner() {
        let work = NSRect(x: 100, y: 50, width: 800, height: 600)
        let frame = WindowSizing.frame(around: NSPoint(x: 500, y: 350), outer: NSSize(width: 1000, height: 700), in: work)
        // The title bar stays reachable: the top edge is the work area's.
        XCTAssertEqual(frame.minX, work.minX)
        XCTAssertEqual(frame.maxY, work.maxY)
    }

    func testASizeSettingChangeFitsExceptForCustomAndTheCompactWindow() {
        XCTAssertEqual(WindowSizing.refitAction(mode: .original, compactLayout: false), .fit)
        XCTAssertEqual(WindowSizing.refitAction(mode: .half, compactLayout: true), .none)
        XCTAssertEqual(WindowSizing.refitAction(mode: .custom, compactLayout: false), .dropPending)
        XCTAssertEqual(WindowSizing.refitAction(mode: .custom, compactLayout: true), .dropPending)
    }

    func testAWaitingFitRunsOnlyInANormalWindow() {
        func due(compact: Bool = false, pip: Bool = false, fullScreen: Bool = false, zoomed: Bool = false, leaving: Bool = false) -> Bool {
            WindowSizing.deferredFitDue(compactLayout: compact, pip: pip, fullScreen: fullScreen, zoomed: zoomed, leavingFullScreen: leaving)
        }
        XCTAssertTrue(due())
        XCTAssertFalse(due(compact: true))
        XCTAssertFalse(due(pip: true))
        XCTAssertFalse(due(fullScreen: true))
        XCTAssertFalse(due(zoomed: true))
        XCTAssertFalse(due(leaving: true))
    }

    @MainActor
    func testACustomSettingDropsAWaitingFitAndAnotherFileReplacesIt() {
        let window = PlayerWindow()
        window.deferredFit = DeferredFit(size: NSSize(width: 640, height: 360), mode: .original)
        window.refit(toVideo: NSSize(width: 640, height: 360), mode: .custom)
        XCTAssertNil(window.deferredFit)
        window.deferredFit = DeferredFit(size: NSSize(width: 640, height: 360), mode: .original)
        window.keepSize(forVideo: NSSize(width: 100, height: 200))
        XCTAssertNil(window.deferredFit)
    }

    @MainActor func testTheMinimumSizeFollowsWhatTheWindowShows() {
        let window = PlayerWindow()
        XCTAssertEqual(window.contentMinSize, NSSize(width: 480, height: 270), "the start screen, as on the other platforms")
        window.showsStart = false
        XCTAssertEqual(window.contentMinSize, Theme.minimumContentSize, "an upright video may be narrow")
        window.setContentSize(NSSize(width: 320, height: 180))
        window.showsStart = true
        XCTAssertEqual(window.contentMinSize, Theme.minimumStartSize)
        let content = window.contentRect(forFrameRect: window.frame).size
        XCTAssertGreaterThanOrEqual(content.width, 480, "the start screen comes back in a window it fits")
        XCTAssertGreaterThanOrEqual(content.height, 270)
    }

    @MainActor
    func testAnUnknownVideoSizeLeavesTheWindowAloneWhenTurned() {
        let window = PlayerWindow()
        let before = window.frame
        window.fitRotated(toVideo: .zero, mode: .custom)
        XCTAssertEqual(window.frame, before)
        window.fitRotated(toVideo: NSSize(width: 0, height: 1080), mode: .custom)
        XCTAssertEqual(window.frame, before)
    }
}
