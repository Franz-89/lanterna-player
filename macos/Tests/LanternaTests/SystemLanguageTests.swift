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
