import AppKit
import XCTest
@testable import Lanterna

/// The keys of the volume slider while it has the keyboard focus.
@MainActor
final class VolumeFocusKeyTests: XCTestCase {
    private let home: UInt16 = 115, end: UInt16 = 119, pageUp: UInt16 = 116

    func testAHeldEndOrHomeKeyJumpsOnce() {
        let bar = BottomBarView()
        let first = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: end, shift: false, current: 100, maximum: 130, step: 5)
        XCTAssertEqual(first?.volume, 130)
        for key in [end, home] {
            XCTAssertNil(ControlsController.volumeFocusKey(
                on: bar.volume, bar: bar, keyCode: key, repeating: true, shift: false, current: 60, maximum: 130, step: 5))
        }
    }

    func testThePageKeysKeepStepping() {
        let bar = BottomBarView()
        let page = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: pageUp, repeating: true, shift: false, current: 60, maximum: 130, step: 5)
        XCTAssertEqual(page?.volume, 70)
    }
}
