import XCTest

@testable import Lanterna

/// The hold that keeps the picture on screen while a paused video changes its log colours.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
@MainActor
final class PictureHoldTests: XCTestCase {
    private let renderer = GLRenderer()

    func testHoldsTheLayerOnScreenUntilReleased() {
        let layer = renderer.makeLayer()
        let hold = renderer.holdPicture()
        XCTAssertNotNil(hold)
        XCTAssertTrue(renderer.keepsPicture(of: layer))
        renderer.releasePicture(hold)
        XCTAssertTrue(AppFixture.wait(timeout: 20) { !renderer.keepsPicture(of: layer) })
    }

    func testALayerMadeDuringTheHoldDraws() {
        let old = renderer.makeLayer()
        _ = renderer.holdPicture()
        let new = renderer.makeLayer()
        XCTAssertTrue(renderer.keepsPicture(of: old))
        XCTAssertFalse(renderer.keepsPicture(of: new))
    }

    func testAnEarlierHoldDoesNotEndALaterOne() throws {
        let layer = renderer.makeLayer()
        let first = try XCTUnwrap(renderer.holdPicture())
        let second = try XCTUnwrap(renderer.holdPicture())
        renderer.endHold(first)
        XCTAssertTrue(renderer.keepsPicture(of: layer))
        renderer.endHold(second)
        XCTAssertFalse(renderer.keepsPicture(of: layer))
    }

    func testAnotherFileEndsTheHold() {
        let layer = renderer.makeLayer()
        _ = renderer.holdPicture()
        renderer.fileLoaded(hasVideo: true, headroom: 1)
        XCTAssertFalse(renderer.keepsPicture(of: layer))
        _ = renderer.holdPicture()
        renderer.modelShown(true)
        XCTAssertFalse(renderer.keepsPicture(of: layer))
        // A model has no picture to keep.
        XCTAssertNil(renderer.holdPicture())
    }

    func testAHoldNobodyReleasesEndsByItself() {
        let layer = renderer.makeLayer()
        renderer.holdLimit = 0.05
        XCTAssertNotNil(renderer.holdPicture())
        XCTAssertTrue(AppFixture.wait(timeout: 20) { !renderer.keepsPicture(of: layer) })
    }
}
