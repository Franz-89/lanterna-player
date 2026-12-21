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

    func testEveryLanguageIsInThePickerOnceWithItsOwnName() {
        XCTAssertEqual(Set(InterfaceLanguage.pickerOrder), Set(Lang.allCases))
        XCTAssertEqual(InterfaceLanguage.pickerOrder.count, Lang.allCases.count)
        XCTAssertEqual(
            InterfaceLanguage.pickerOrder.map(InterfaceLanguage.nativeName),
            ["Italiano", "English", "Español", "Français", "Deutsch", "Português (Brasil)", "Русский", "简体中文", "日本語", "한국어"])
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
            autoUpdate: nil, uiLanguage: language, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
    }

    private func uiRow(_ settings: Settings) -> SettingsRow { SettingsRows.rows(for: settings).first { $0.id == .uiLanguage }! }

    func testTheRowOffersAutomaticThenEveryLanguageInItsOwnName() {
        let row = uiRow(settings(nil))
        XCTAssertEqual(row.id, .uiLanguage)
        XCTAssertEqual(row.label, "Lingua")
        guard case .stepper(let options, let selected) = row.control else { return XCTFail("a stepper") }
        XCTAssertEqual(options.first, "Automatica")
        XCTAssertEqual(Array(options.dropFirst()), InterfaceLanguage.pickerOrder.map(InterfaceLanguage.nativeName))
        XCTAssertEqual(selected, 0)
    }

    func testTheSelectedOptionFollowsTheSetting() {
        XCTAssertEqual(uiRow(settings("de")).selectedLabel, "Deutsch")
        XCTAssertEqual(uiRow(settings("zh-Hans")).selectedLabel, "简体中文")
        XCTAssertEqual(uiRow(settings("pt-PT")).selectedLabel, "Português (Brasil)")
        XCTAssertEqual(uiRow(settings("klingon")).selectedLabel, "Automatica")
    }

    func testChoosingALanguageSavesItsCodeAndAutomaticClearsIt() {
        var s = settings(nil)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .uiLanguage, index: 9), to: &s))
        XCTAssertEqual(s.uiLanguage, "ja")
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .uiLanguage, index: 6), to: &s))
        XCTAssertEqual(s.uiLanguage, "pt-BR")
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .uiLanguage, index: 6), to: &s))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .uiLanguage, index: 0), to: &s))
        XCTAssertNil(s.uiLanguage)
    }

    func testResolveFollowsTheSavedChoice() {
        XCTAssertEqual(InterfaceLanguage.resolve(settings("ko")), .ko)
    }

    func testTheRowsAreRebuiltInTheNewLanguage() {
        Strings.setLanguage(.de)
        let rows = SettingsRows.rows(for: settings("de"))
        let ui = rows.first { $0.id == .uiLanguage }!, audio = rows.first { $0.id == .audioLanguage }!
        XCTAssertEqual(ui.label, Strings.text(.settingUiLanguage, in: .de))
        XCTAssertEqual(audio.label, Strings.text(.settingAudioLanguage, in: .de))
        XCTAssertEqual(audio.selectedLabel, Strings.text(.langIt, in: .de))
    }
}
