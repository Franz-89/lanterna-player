import LanternaCore
import XCTest
@testable import Lanterna

final class InterfaceLanguageTests: XCTestCase {
    func testTagsMapToTheBundledLanguages() {
        let cases: [(String, Lang?)] = [
            ("it", .it), ("it-IT", .it), ("en", .en), ("en-GB", .en), ("en-US", .en), ("es-419", .es), ("fr-CA", .fr), ("de-AT", .de),
            ("pt", .ptBR), ("pt-BR", .ptBR), ("pt_BR", .ptBR), ("pt-PT", .ptBR), ("ru-RU", .ru),
            ("zh-Hans", .zhHans), ("zh-Hans-CN", .zhHans), ("zh-CN", .zhHans), ("zh-SG", .zhHans), ("zh", .zhHans),
            ("zh-Hant", nil), ("zh-Hant-TW", nil), ("zh-TW", nil), ("zh-HK", nil), ("zh-MO", nil),
            ("ja-JP", .ja), ("ko-KR", .ko), ("JA", .ja), (" de ", .de), ("nl-NL", nil), ("", nil), ("xx", nil),
        ]
        for (tag, expected) in cases {
            XCTAssertEqual(InterfaceLanguage.match(tag), expected, tag)
        }
    }

    func testTheSettingWinsOverTheSystemLanguages() {
        let (lang, source) = InterfaceLanguage.choose(setting: "ja", system: ["fr-FR", "de-DE"])
        XCTAssertEqual(lang, .ja)
        XCTAssertEqual(source, .setting)
    }

    func testTheFirstSystemLanguageThatIsBundledIsUsed() {
        let (lang, source) = InterfaceLanguage.choose(setting: nil, system: ["nl-NL", "zh-Hant-TW", "ko-KR", "en-US"])
        XCTAssertEqual(lang, .ko)
        XCTAssertEqual(source, .system)
    }

    func testASettingThatMatchesNothingIsSkipped() {
        XCTAssertEqual(InterfaceLanguage.choose(setting: "klingon", system: ["es-ES"]).lang, .es)
    }

    func testEnglishIsTheLastResort() {
        let (lang, source) = InterfaceLanguage.choose(setting: nil, system: ["nl-NL", "sv-SE"])
        XCTAssertEqual(lang, .en)
        XCTAssertEqual(source, .fallback)
        XCTAssertEqual(InterfaceLanguage.choose(setting: nil, system: []).lang, .en)
    }

    func testLanguageCodesRoundTrip() {
        for lang in Lang.allCases { XCTAssertEqual(InterfaceLanguage.match(lang.code), lang) }
    }
}

final class InterfaceLanguageRowTests: XCTestCase {
    override func tearDown() {
        Strings.setLanguage(.it)
        super.tearDown()
    }

    private func settings(_ language: String?) -> Settings {
        Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: language, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castAutoSearch: true, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
    }

    private func uiItems(_ settings: Settings) -> [PanelItem] {
        let bridge = PanelBridge.settings(settings: settings, hardware: testHardware(), speechBytes: 0, height: 4000, host: PanelTextMeasure())
        return bridge.scene().items.filter { $0.name == Strings.text(.settingUiLanguage) && $0.role == .text }
    }

    func testTheRowShowsTheSelectedLanguageInItsOwnName() {
        XCTAssertEqual(uiItems(settings("de")).first?.value, "Deutsch")
        XCTAssertEqual(uiItems(settings("zh-Hans")).first?.value, "简体中文")
        XCTAssertEqual(uiItems(settings("pt-PT")).first?.value, "Português (Brasil)")
        XCTAssertEqual(uiItems(settings("klingon")).first?.value, "Automatica")
    }

    func testChoosingALanguageSavesItsCodeAndAutomaticClearsIt() {
        var s = settings(nil)
        func choose(_ index: UInt32) -> Bool {
            guard let changed = settingsAfterChoice(settings: s, row: .uiLanguage, index: index) else { return false }
            s = changed
            return true
        }
        XCTAssertTrue(choose(9))
        XCTAssertEqual(s.uiLanguage, "ja")
        XCTAssertTrue(choose(6))
        XCTAssertEqual(s.uiLanguage, "pt-BR")
        XCTAssertFalse(choose(6))
        XCTAssertTrue(choose(0))
        XCTAssertNil(s.uiLanguage)
    }

    func testResolveFollowsTheSavedChoice() {
        XCTAssertEqual(InterfaceLanguage.resolve(settings("ko")), .ko)
    }

    func testTheRowsAreRebuiltInTheNewLanguage() {
        Strings.setLanguage(.de)
        Strings.handOverTexts()
        let bridge = PanelBridge.settings(
            settings: settings("de"), hardware: testHardware(), speechBytes: 0, height: 4000, host: PanelTextMeasure())
        let items = bridge.scene().items
        let ui = items.first { $0.name == Strings.text(.settingUiLanguage, in: .de) }
        let audio = items.first { $0.name == Strings.text(.settingAudioLanguage, in: .de) && $0.role == .text }
        XCTAssertNotNil(ui)
        XCTAssertEqual(audio?.value, Strings.text(.langIt, in: .de))
    }
}
