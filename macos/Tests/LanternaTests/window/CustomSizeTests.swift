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
