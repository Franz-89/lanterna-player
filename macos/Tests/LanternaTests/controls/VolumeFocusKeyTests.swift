import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

/// The keys of the volume controls while one has the keyboard focus: the rule is the core's, the translation is here.
@MainActor
final class VolumeFocusKeyTests: XCTestCase {
    private let end: UInt16 = 119, pageUp: UInt16 = 116
    private let bar = BottomBarView()

    private func change(
        _ control: NSView?, _ keyCode: UInt16, repeating: Bool = false, mods: NSEvent.ModifierFlags = [], current: Double
    ) -> VolumeKeyChange? {
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil, characters: "",
            charactersIgnoringModifiers: "", isARepeat: repeating, keyCode: keyCode)!
        return ControlsController.volumeFocusKey(on: control, bar: bar, event: event, current: current, maximum: 130, step: 5)
    }

    func testTheSliderJumpsOnceAndPages() {
        XCTAssertEqual(change(bar.volume, end, current: 100)?.volume, 130)
        XCTAssertNil(change(bar.volume, end, repeating: true, current: 60))
        XCTAssertEqual(change(bar.volume, pageUp, repeating: true, current: 60)?.volume, 70)
    }

    func testTheSpeakerHasTheArrowsOnlyAndOtherControlsNothing() {
        XCTAssertEqual(change(bar.mute, KeyMap.up, current: 60), VolumeKeyChange(volume: 65, unmute: true))
        XCTAssertNil(change(bar.mute, end, current: 60))
        XCTAssertNil(change(bar.next, KeyMap.up, current: 60))
        XCTAssertNil(change(bar.mute, KeyMap.left, mods: .shift, current: 60))
    }
}
