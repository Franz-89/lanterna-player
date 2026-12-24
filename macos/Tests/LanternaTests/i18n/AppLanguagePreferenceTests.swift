import XCTest
@testable import Lanterna

/// A store in memory: nothing is written to the user's preferences.
private final class MemoryStore: AppLanguagePreference.Store {
    var codes: [String]?
    /// A value of another type under the key: not a list of languages, but there.
    var wrongType = false
    var writes = 0
    func languages() -> [String]? { codes }
    func hasValue() -> Bool { codes != nil || wrongType }
    func setLanguages(_ codes: [String]) {
        self.codes = codes
        writes += 1
    }
    func removeLanguages() {
        codes = nil
        wrongType = false
    }
}

final class AppLanguagePreferenceTests: XCTestCase {
    private var store = MemoryStore()

    override func setUp() { store = MemoryStore() }

    func testAChosenLanguageIsWrittenAsItsCode() {
        AppLanguagePreference.apply(setting: "ja", store: store)
        XCTAssertEqual(store.codes, ["ja"])
    }

    func testARegionalTagIsWrittenAsTheBundledCode() {
        AppLanguagePreference.apply(setting: "pt_PT", store: store)
        XCTAssertEqual(store.codes, ["pt-BR"])
    }

    func testTheSameLanguageIsNotWrittenAgain() {
        store.codes = ["de"]
        AppLanguagePreference.apply(setting: "de", store: store)
        XCTAssertEqual(store.codes, ["de"])
        XCTAssertEqual(store.writes, 0)
    }

    func testAnotherLanguageReplacesTheStoredOne() {
        store.codes = ["de"]
        AppLanguagePreference.apply(setting: "ko", store: store)
        XCTAssertEqual(store.codes, ["ko"])
    }

    func testAutomaticRemovesTheKey() {
        store.codes = ["ja"]
        AppLanguagePreference.apply(setting: nil, store: store)
        XCTAssertNil(store.codes)
    }

    func testAStoredValueOfTheWrongTypeIsRemovedOnAutomatic() {
        store.wrongType = true
        AppLanguagePreference.apply(setting: nil, store: store)
        XCTAssertFalse(store.hasValue())
    }

    func testAValueThatMatchesNothingRemovesTheKey() {
        store.codes = ["ja"]
        AppLanguagePreference.apply(setting: "zh-TW", store: store)
        XCTAssertNil(store.codes)
    }

    func testLaunchWritesAChosenLanguage() {
        AppLanguagePreference.syncAtLaunch(setting: "fr", store: store)
        XCTAssertEqual(store.codes, ["fr"])
    }

    func testLaunchOnAutomaticKeepsAPerAppLanguageFromSystemSettings() {
        store.codes = ["es"]
        AppLanguagePreference.syncAtLaunch(setting: nil, store: store)
        XCTAssertEqual(store.codes, ["es"])
    }
}
