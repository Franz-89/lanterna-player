import XCTest
import LanternaCore
@testable import Lanterna

/// The speed label follows the interface language, and the menus grey while a file loads.
@MainActor
final class MenuTextAndAvailabilityTests: XCTestCase {
    override func tearDown() { Strings.setLanguage(.it) }

    func testSpeedLabelFollowsTheInterfaceLanguage() {
        Strings.setLanguage(.en)
        XCTAssertEqual(Strings.speedLabel(0.75), "0.75×")
        Strings.setLanguage(.it)
        XCTAssertEqual(Strings.speedLabel(0.75), "0,75×")
        Strings.setLanguage(.en)
        XCTAssertEqual(Strings.speedLabel(1.5), "1.5×")
        XCTAssertEqual(Strings.speedLabel(1), Strings.speedNormalLabel)
    }

    func testMenusAreGreyWhileAFileLoads() {
        var context = MenuFacts(hasMedia: true, playlistCount: 3)
        XCTAssertTrue(MenuRules.isEnabled(.shuffle, context))
        XCTAssertTrue(MenuRules.isEnabled(.fillScreen, context))
        context.loading = true
        XCTAssertFalse(MenuRules.isEnabled(.shuffle, context))
        XCTAssertFalse(MenuRules.isEnabled(.fillScreen, context))
    }
}
