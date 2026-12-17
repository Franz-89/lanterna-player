import XCTest
@testable import Lanterna

final class AppLanguagePreferenceTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() {
        suite = "lanterna-test-\(UUID())"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        defaults = nil
    }

    func testAChosenLanguageIsWrittenAsItsCode() {
        AppLanguagePreference.apply(setting: "ja", defaults: defaults)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["ja"])
    }

    func testARegionalTagIsWrittenAsTheBundledCode() {
        AppLanguagePreference.apply(setting: "pt_PT", defaults: defaults)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["pt-BR"])
    }

    func testTheSameLanguageIsNotWrittenAgain() {
        defaults.set(["de"], forKey: "AppleLanguages")
        let before = defaults.persistentDomain(forName: suite)
        AppLanguagePreference.apply(setting: "de", defaults: defaults)
        XCTAssertEqual(defaults.persistentDomain(forName: suite)?["AppleLanguages"] as? [String], ["de"])
        XCTAssertEqual(before?["AppleLanguages"] as? [String], ["de"])
    }

    func testAnotherLanguageReplacesTheStoredOne() {
        defaults.set(["de"], forKey: "AppleLanguages")
        AppLanguagePreference.apply(setting: "ko", defaults: defaults)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["ko"])
    }

    func testAutomaticRemovesTheKey() {
        defaults.set(["ja"], forKey: "AppleLanguages")
        AppLanguagePreference.apply(setting: nil, defaults: defaults)
        XCTAssertNil(defaults.persistentDomain(forName: suite)?["AppleLanguages"])
    }

    func testAValueThatMatchesNothingRemovesTheKey() {
        defaults.set(["ja"], forKey: "AppleLanguages")
        AppLanguagePreference.apply(setting: "zh-TW", defaults: defaults)
        XCTAssertNil(defaults.persistentDomain(forName: suite)?["AppleLanguages"])
    }

    func testLaunchWritesAChosenLanguage() {
        AppLanguagePreference.syncAtLaunch(setting: "fr", defaults: defaults)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["fr"])
    }

    func testLaunchOnAutomaticKeepsAPerAppLanguageFromSystemSettings() {
        defaults.set(["es"], forKey: "AppleLanguages")
        AppLanguagePreference.syncAtLaunch(setting: nil, defaults: defaults)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["es"])
    }
}
