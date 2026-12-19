import XCTest
@testable import Lanterna

final class StringsTests: XCTestCase {
    override func tearDown() {
        Strings.setLanguage(.it)
        super.tearDown()
    }

    func testEveryLanguageHasEveryTextAndNoneIsEmpty() {
        let count = StringTables.all[0].count
        for lang in Lang.allCases {
            XCTAssertEqual(StringTables.all[lang.rawValue].count, count, lang.code)
            XCTAssertFalse(StringTables.all[lang.rawValue].contains(""), lang.code)
        }
    }

    func testItalianIsTheDefaultAndReadsTheSameAsBefore() {
        XCTAssertEqual(Strings.language, .it)
        XCTAssertEqual(Strings.settings, "Impostazioni…")
        XCTAssertEqual(Strings.seekForward(5), "Avanti di 5 s")
        XCTAssertEqual(Strings.seekOffset(-5), "−5 s")
        XCTAssertEqual(Strings.seekOffset(10), "+10 s")
        XCTAssertEqual(Strings.volume(80), "Volume 80 %")
        XCTAssertEqual(Strings.speed(1.5), "Velocità 1,5×")
        XCTAssertEqual(Strings.speed(2), "Velocità 2×")
        XCTAssertEqual(Strings.emptyHint, "Trascina qui un video o premi ⌘O")
        XCTAssertEqual(Strings.aboutVersionLabel("1.2.3"), "Versione 1.2.3")
        XCTAssertEqual(Strings.seekValue(position: 83, duration: 296), "1:23 di 4:56")
        XCTAssertEqual(Strings.audioWindowTitle(title: "Brano", artist: "Artista"), "Brano – Artista")
        XCTAssertEqual(Strings.audioDetails(artist: "Artista", album: "Album"), "Artista · Album")
        XCTAssertEqual(Strings.trackLabel(title: nil, lang: "ita", id: 1), "Italiano")
        XCTAssertEqual(Strings.trackLabel(title: "Commento", lang: "en", id: 2), "Inglese (Commento)")
        XCTAssertEqual(Strings.trackLabel(title: nil, lang: nil, id: 3), "Traccia 3")
    }

    func testTheDecimalSeparatorFollowsTheLanguage() {
        let comma: Set<Lang> = [.it, .es, .fr, .de, .ptBR, .ru]
        for lang in Lang.allCases {
            Strings.setLanguage(lang)
            XCTAssertEqual(Strings.decimal(0.75), comma.contains(lang) ? "0,75" : "0.75", lang.code)
            XCTAssertTrue(Strings.speed(0.75).contains(comma.contains(lang) ? "0,75" : "0.75"), "\(lang.code): \(Strings.speed(0.75))")
        }
        Strings.setLanguage(.en)
        XCTAssertEqual(Strings.speed(1.25), "Speed 1.25×")
        XCTAssertEqual(Strings.speed(1), "Speed 1×")
    }

    func testSwitchingLanguageChangesEveryMemberAtOnce() {
        Strings.setLanguage(.en)
        XCTAssertEqual(Strings.settingsTitle, "Settings")
        XCTAssertEqual(Strings.volume(50), "Volume 50 %")
        Strings.setLanguage(.ja)
        XCTAssertEqual(Strings.settingsTitle, Strings.text(.settingsTitle, in: .ja))
        XCTAssertNotEqual(Strings.settingsTitle, "Settings")
        XCTAssertEqual(Strings.languageName("de"), Strings.text(.langDe, in: .ja))
    }

    func testMacTextsOverrideAndAddToTheSharedOnes() {
        for lang in Lang.allCases {
            Strings.setLanguage(lang)
            XCTAssertTrue(Strings.emptyHint.contains("⌘O"), "\(lang.code): the Mac hint names Command-O")
            XCTAssertFalse(Strings.emptyHint.contains("Ctrl"), lang.code)
            XCTAssertTrue(Strings.hide.contains("Lanterna"), lang.code)
            XCTAssertTrue(Strings.seekForward(5).contains("5"), lang.code)
        }
    }

    func testPlaceholdersAreAllFilled() {
        for lang in Lang.allCases {
            Strings.setLanguage(lang)
            let texts = [
                Strings.seekForward(5), Strings.seekBack(10), Strings.seekOffset(-3), Strings.seekOffset(3), Strings.speed(1.5),
                Strings.volume(50), Strings.resume(75), Strings.fieldOfView(90), Strings.compassValue(heading: 10, fov: 90),
                Strings.audioTrack("x"), Strings.subtitleTrack("x"), Strings.aspectRatio("x"), Strings.aboutVersionLabel("1.0"),
                Strings.percent(40), Strings.seekValue(position: 1, duration: 2), Strings.videoArea(title: "t"),
                Strings.audioWindowTitle(title: "t", artist: "a"), Strings.audioDetails(artist: "a", album: "b"),
                Strings.trackLabel(title: "t", lang: "en", id: 1), Strings.trackLabel(title: nil, lang: nil, id: 4),
                Strings.seekStep(5), Strings.volumeStep(5),
            ]
            for text in texts { XCTAssertFalse(text.contains("{") || text.contains("}"), "\(lang.code): \(text)") }
        }
    }

    func testFormatKeepsUnknownPlaceholders() {
        XCTAssertEqual(Strings.format(.seekStep, ["other": "x"]), "{value} s")
    }
}
