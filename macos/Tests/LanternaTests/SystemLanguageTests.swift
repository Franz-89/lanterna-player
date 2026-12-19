import XCTest
@testable import Lanterna

final class SystemLanguageTests: XCTestCase {
    func testFirstPreferredLanguageIsUsed() {
        XCTAssertEqual(SystemLanguage.first(of: ["it-IT", "en-US"]), "it-IT")
    }

    func testEmptyEntriesAreSkipped() {
        XCTAssertEqual(SystemLanguage.first(of: ["", "  ", "pt-BR"]), "pt-BR")
    }

    func testNoLanguageGivesNil() {
        XCTAssertNil(SystemLanguage.first(of: []))
    }
}

final class SystemLanguageGlobalListTests: XCTestCase {
    func testTheGlobalListWinsOverTheAppOverride() {
        XCTAssertEqual(SystemLanguage.preferred(global: ["it-IT", "en-US"], fallback: ["ja"]), ["it-IT", "en-US"])
    }

    func testWithoutAGlobalListTheFallbackIsUsed() {
        XCTAssertEqual(SystemLanguage.preferred(global: nil, fallback: ["ja"]), ["ja"])
        XCTAssertEqual(SystemLanguage.preferred(global: [], fallback: ["ja"]), ["ja"])
    }

    func testAutomaticGoesBackToTheMacLanguageNotTheOverride() {
        let lang = InterfaceLanguage.choose(setting: nil, system: SystemLanguage.preferred(global: ["it-IT"], fallback: ["ja"])).lang
        XCTAssertEqual(lang, .it)
    }
}
