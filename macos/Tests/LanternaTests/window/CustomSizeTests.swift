import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The "Custom" window size: which videos size the window.
final class CustomSizeTests: XCTestCase {
    private var window: PlayerWindow!
    private let wide = NSSize(width: 1920, height: 800)
    private let tall = NSSize(width: 1080, height: 1920)

    override func setUp() {
        _ = NSApplication.shared
        window = PlayerWindow()
        // As on a first launch, whatever this Mac remembers from the app.
        window.restoredFrame = nil
        window.restoredFromLastRun = false
    }

    override func tearDown() { window.close() }

    private var shape: CGFloat {
        let content = window.contentRect(forFrameRect: window.frame).size
        return content.width / content.height
    }

    func testEveryVideoIsFittedUntilTheUserShapesTheWindow() throws {
        window.fit(toVideo: wide, mode: .custom)
        let area = try XCTUnwrap(window.screen ?? NSScreen.main).visibleFrame
        // Moved off the middle of the screen: the next video must be fitted where the window is.
        window.setFrameOrigin(NSPoint(x: area.midX - window.frame.width / 2 - 20, y: area.midY - window.frame.height / 2))
        let centre = NSPoint(x: window.frame.midX, y: window.frame.midY)
        window.fit(toVideo: tall, mode: .custom)
        XCTAssertEqual(shape, tall.width / tall.height, accuracy: 0.02)
        XCTAssertEqual(window.frame.midX, centre.x, accuracy: 2)
        XCTAssertEqual(window.frame.midY, centre.y, accuracy: 2)
    }

    func testAResizedWindowIsLeftAlone() {
        window.fit(toVideo: wide, mode: .custom)
        window.noteUserResize()
        let frame = window.frame
        window.fit(toVideo: tall, mode: .custom)
        XCTAssertEqual(window.frame, frame)
    }

    /// What the delegate does when the frame changed.
    private func changedOutside(_ change: () -> Void) {
        change()
        window.noteFrameChanged()
    }

    private func assertLeftAlone(file: StaticString = #filePath, line: UInt = #line) {
        let frame = window.frame
        window.fit(toVideo: tall, mode: .custom)
        XCTAssertEqual(window.frame, frame, file: file, line: line)
    }

    func testAWindowMovedByHandIsLeftAlone() {
        window.fit(toVideo: wide, mode: .custom)
        window.noteUserMove()
        assertLeftAlone()
    }

    func testASizeTheAppDidNotAskForIsTheUsers() {
        window.fit(toVideo: wide, mode: .custom)
        window.noteFrameChanged()
        XCTAssertFalse(window.userResized, "the app's own sizing does not count")
        changedOutside { window.setContentSize(NSSize(width: 700, height: 500)) }
        assertLeftAlone()
    }

    func testAWindowThatHasBeenInFullScreenIsLeftAlone() {
        window.fit(toVideo: wide, mode: .custom)
        window.noteWillEnterFullScreen()
        window.noteWillExitFullScreen()
        window.leavingFullScreen = false
        assertLeftAlone()
    }

    func testAFitAlreadyWaitingStillRuns() {
        window.fit(toVideo: wide, mode: .custom)
        window.deferredFit = DeferredFit(size: tall, mode: .custom)
        window.noteUserMove()
        window.runDeferredFit()
        XCTAssertEqual(shape, tall.width / tall.height, accuracy: 0.02)
    }

    func testAnEdgeDraggedByTheUserTakesThePlaceOfAWaitingFit() {
        window.fit(toVideo: wide, mode: .custom)
        window.deferredFit = DeferredFit(size: tall, mode: .custom)
        window.noteUserResize()
        XCTAssertNil(window.deferredFit)
        window.deferredFit = DeferredFit(size: tall, mode: .original)
        window.noteUserResize()
        XCTAssertNotNil(window.deferredFit, "a fixed size is applied anyway")
    }

    func testTheCompactWindowSaysNothingAboutTheVideoOne() {
        window.setLayout(.compact)
        window.noteUserMove()
        window.noteWillEnterFullScreen()
        XCTAssertFalse(window.userResized)
    }

    func testAFrameFromTheLastRunTakesTheFirstVideoOnly() {
        window.restoredFrame = window.frame
        window.restoredFromLastRun = true
        window.fit(toVideo: wide, mode: .custom)
        XCTAssertEqual(shape, wide.width / wide.height, accuracy: 0.02)
        let frame = window.frame
        window.fit(toVideo: tall, mode: .custom)
        XCTAssertEqual(window.frame, frame)
    }
}
