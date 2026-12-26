import LanternaCore
import XCTest
@testable import Lanterna

final class SpeechSettingsMergeTests: XCTestCase {
    private func settings() -> Settings {
        Settings(
            audioLanguages: [], subtitleLanguages: [], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5, autoUpdate: nil, uiLanguage: nil, windowSize: .original,
            window: nil, levelHorizon: true, castQuality: .auto, castAutoSearch: true, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
    }

    func testASpeechUpdateKeepsSettingsChangedMeanwhile() {
        var stale = settings()
        stale.translateAuto = true
        stale.speechTurboRtf = 2.5
        var current = settings()
        current.subtitleScale = .large
        current.volume = 80
        let merged = SpeechUI.applying(speech: stale, onto: current)
        XCTAssertEqual(merged.subtitleScale, .large)
        XCTAssertEqual(merged.volume, 80)
        XCTAssertTrue(merged.translateAuto)
        XCTAssertEqual(merged.speechTurboRtf, 2.5)
    }
}
