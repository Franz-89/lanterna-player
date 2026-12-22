import AppKit
import XCTest
import LanternaCore
@testable import Lanterna

/// The speed label follows the interface language, the menus grey while a file loads, a held End key does not jump,
/// and the seek bar skips a report that changes nothing it shows.
@MainActor
final class MacAppBehaviourTests: XCTestCase {
    override func tearDown() { Strings.setLanguage(.it) }

    func testSpeedLabelFollowsTheInterfaceLanguage() {
        Strings.setLanguage(.en)
        XCTAssertEqual(MenuModel.speedLabel(0.75), "0.75×")
        Strings.setLanguage(.it)
        XCTAssertEqual(MenuModel.speedLabel(0.75), "0,75×")
        Strings.setLanguage(.en)
        XCTAssertEqual(MenuModel.speedLabel(1.5), "1.5×")
        XCTAssertEqual(MenuModel.speedLabel(1), Strings.speedNormalLabel)
    }

    func testMenusAreGreyWhileAFileLoads() {
        var context = MenuContext(hasMedia: true, playlistCount: 3)
        XCTAssertTrue(MenuRules.isEnabled(.shuffle, context))
        XCTAssertTrue(MenuRules.isEnabled(.fillScreen, context))
        context.loading = true
        XCTAssertFalse(MenuRules.isEnabled(.shuffle, context))
        XCTAssertFalse(MenuRules.isEnabled(.fillScreen, context))
    }

    func testAHeldEndKeyOnTheVolumeSliderJumpsOnce() {
        let bar = BottomBarView()
        let end: UInt16 = 119
        let first = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: end, shift: false, current: 100, maximum: 130, step: 5)
        XCTAssertEqual(first?.volume, 130)
        let held = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: end, repeating: true, shift: false, current: 60, maximum: 130, step: 5)
        XCTAssertNil(held)
        let home = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: 115, repeating: true, shift: false, current: 60, maximum: 130, step: 5)
        XCTAssertNil(home)
        // The page keys keep stepping while held.
        let page = ControlsController.volumeFocusKey(
            on: bar.volume, bar: bar, keyCode: 116, repeating: true, shift: false, current: 60, maximum: 130, step: 5)
        XCTAssertEqual(page?.volume, 70)
    }

    func testTheSeekBarSkipsAMoveSmallerThanHalfAPoint() {
        let bar = BottomBarView()
        bar.setFrameSize(NSSize(width: 960, height: Theme.barH))
        var model = BarModel(hasMedia: true, position: 10, duration: 100_000)
        bar.apply(model)
        let before = bar.seek.value
        model.position = 11
        bar.apply(model)
        XCTAssertEqual(bar.seek.value, before, "one second of a very long file is under half a point")
        XCTAssertEqual(bar.elapsed.text, TimeFormat.clock(11))
        model.position = 50_000
        bar.apply(model)
        XCTAssertEqual(bar.seek.value, 0.5, accuracy: 1e-9)
    }
}
