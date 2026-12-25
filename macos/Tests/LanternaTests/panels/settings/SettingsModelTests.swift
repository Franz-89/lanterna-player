import LanternaCore
import XCTest
@testable import Lanterna

final class SettingsModelTests: XCTestCase {
    private func settings(_ edit: (inout Settings) -> Void = { _ in }) -> Settings {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
        edit(&s)
        return s
    }

    private func panel(height: CGFloat = 700) -> SettingsPanelModel {
        SettingsPanelModel(rows: SettingsRows.rows(for: settings()), height: height)
    }

    private func index(_ id: SettingsRowID, in rows: [SettingsRow]) -> Int { rows.firstIndex { $0.id == id }! }

    func testRowsReflectTheSettings() {
        let rows = SettingsRows.rows(for: settings {
            $0.audioLanguages = ["fr", "en"]; $0.subtitleLanguages = []; $0.subtitleMode = .always
            $0.rememberPosition = false; $0.seekStepSecs = 10; $0.volumeStep = 2
        })
        func row(_ id: SettingsRowID) -> SettingsRow { rows[index(id, in: rows)] }
        XCTAssertEqual(row(.uiLanguage).selectedLabel, Strings.text(.settingUiLanguageAuto))
        XCTAssertEqual(row(.audioLanguage).selectedLabel, "Francese")
        XCTAssertEqual(row(.subtitleLanguage).selectedLabel, Strings.text(.noLanguage))
        XCTAssertEqual(row(.subtitleMode).selected, 1)
        XCTAssertEqual(row(.rememberPosition).selected, 0)
        XCTAssertEqual(row(.windowSize).selectedLabel, Strings.text(.windowSizeOriginal))
        XCTAssertEqual(row(.seekStep).selectedLabel, "10 s")
        XCTAssertEqual(row(.volumeStep).selectedLabel, "2 %")
    }

    // MARK: Hardware fixtures

    private func hardware(
        chip: String = "Apple M2 Pro", memoryGb: UInt32 = 16, hasGpu: Bool = true,
        light: ModelAvailability = .available, accurate: ModelAvailability = .available,
        slow: Bool = false, speechFits: Bool = true
    ) -> HardwareState {
        HardwareState(
            chip: chip, memoryGb: memoryGb, hasGpu: hasGpu, light: light, accurate: accurate, accurateMaySlowDown: slow,
            speechAccurateFits: speechFits)
    }

    private var apple16: HardwareState { hardware() }
    private var apple8: HardwareState { hardware(chip: "Apple M1", memoryGb: 8, accurate: .needsMemory(ramGib: 16)) }
    private var intel: HardwareState {
        hardware(chip: "", memoryGb: 32, hasGpu: false, light: .noAppleChip, accurate: .noAppleChip, speechFits: false)
    }

    /// The speech and translation rows: the model of the speech, the graphics card, the translation model, the
    /// switch, and the space with its button.
    func testSpeechRowsChooseTheModelsShowTheCardAndOfferTheButton() {
        var s = settings()
        let rows = SettingsRows.rows(for: s, hardware: apple16, speechBytes: 574_041_195)
        func row(_ id: SettingsRowID) -> SettingsRow { rows[index(id, in: rows)] }
        XCTAssertEqual(row(.speechModel).selectedLabel, Strings.text(.speechModelAuto))
        XCTAssertEqual(row(.graphicsCard).control, .info(value: "Apple M2 Pro · 16 GB"))
        XCTAssertEqual(row(.translationModel).selectedLabel, Strings.text(.translationModelAuto))
        XCTAssertEqual(
            row(.translationModel).control,
            .segmented(
                options: [Strings.text(.translationModelAuto), Strings.text(.translationModelLight), Strings.text(.translationModelAccurate)],
                selected: 0))
        XCTAssertEqual(
            row(.speechSpace).control,
            .action(value: Strings.format(.speechSpaceValue, ["size": "574"]), button: Strings.text(.speechSpaceDelete)))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .speechModel, index: 1), to: &s))
        XCTAssertEqual(s.speechModel, .accurate)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translationModel, index: 2), to: &s))
        XCTAssertEqual(s.translationChoice, .accurate)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translationModel, index: 1), to: &s))
        XCTAssertEqual(s.translationChoice, .light)
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .translationModel, index: 9), to: &s), "no such choice")
        // The card is shown only and the button changes no setting.
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .graphicsCard, index: 1), to: &s))
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .speechSpace, index: 1), to: &s))
    }

    /// What a Mac with 16 GB, one with 8 GB and an Intel one are told about the translation models.
    func testTheTranslationRowTellsWhatEachMacCanRun() {
        let s = settings()
        func row(_ hw: HardwareState, _ settings: Settings? = nil) -> SettingsRow {
            let rows = SettingsRows.rows(for: settings ?? s, hardware: hw)
            return rows[index(.translationModel, in: rows)]
        }
        let big = row(apple16)
        XCTAssertEqual(big.detail, Strings.text(.translationModelHintGpu))
        XCTAssertEqual(big.disabled, [false, false, false])
        let small = row(apple8)
        XCTAssertEqual(small.disabled, [false, false, true])
        let reason = Strings.format(.translationNeedsGpu, ["size": "16"])
        XCTAssertEqual(
            small.detail,
            [Strings.text(.translationModelHintLightGpu),
             Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelAccurate), "reason": reason])].joined(separator: "\n"))
        XCTAssertEqual(row(hardware(slow: true)).detail, Strings.text(.translationModelHint8gb))
        let none = row(intel)
        XCTAssertEqual(none.disabled, [false, true, true])
        let apple = Strings.text(.macTranslationNeedsAppleChip)
        XCTAssertEqual(
            none.detail,
            [Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelLight), "reason": apple]),
             Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelAccurate), "reason": apple])].joined(separator: "\n"))
        // A saved choice that cannot run here shows as Automatic, and the setting is left as it is.
        var accurate = s
        accurate.translationChoice = .accurate
        XCTAssertEqual(row(apple8, accurate).selected, 0)
        XCTAssertEqual(row(apple16, accurate).selected, 2)
        XCTAssertEqual(accurate.translationChoice, .accurate)
        // The card line, with and without a chip.
        let rows = SettingsRows.rows(for: s, hardware: intel)
        XCTAssertEqual(rows[index(.graphicsCard, in: rows)].control, .info(value: Strings.text(.graphicsCardNone)))
    }

    /// The speech Accurate model needs a GPU with 2 GB: without one it is dimmed, explained, and acts as Automatic.
    func testTheSpeechAccurateModelIsDimmedWithoutAGpu() {
        var s = settings()
        s.speechModel = .accurate
        let rows = SettingsRows.rows(for: s, hardware: intel)
        let row = rows[index(.speechModel, in: rows)]
        XCTAssertEqual(row.disabled, [false, true, false])
        XCTAssertEqual(row.detail, Strings.text(.speechAccurateNeedsGpu))
        XCTAssertEqual(row.selected, 0)
        XCTAssertEqual(s.speechModel, .accurate)
        let fits = SettingsRows.rows(for: s, hardware: apple16)
        XCTAssertEqual(fits[index(.speechModel, in: fits)].selected, 1)
        XCTAssertEqual(fits[index(.speechModel, in: fits)].hint, Strings.text(.settingSpeechModelHint))
    }

    /// A dimmed choice cannot be clicked, and the arrow keys and Return pass over it; the card line takes no focus.
    func testDimmedChoicesAndTheCardLineAreSkipped() {
        let rows = SettingsRows.rows(for: settings(), hardware: apple8)
        var panel = SettingsPanelModel(rows: rows, height: 2000)
        let t = index(.translationModel, in: rows), g = index(.graphicsCard, in: rows)
        XCTAssertEqual(panel.click(.segment(t, 2)), .none, "Accurate does not fit this Mac")
        XCTAssertEqual(panel.click(.segment(t, 1)), .changed(SettingsChange(row: .translationModel, index: 1)))
        panel.focus = .row(t)
        XCTAssertEqual(panel.key(.right), .none, "the next choice is dimmed, and there is none after it")
        XCTAssertEqual(panel.key(.left), .changed(SettingsChange(row: .translationModel, index: 0)))
        XCTAssertEqual(panel.key(.activate), .changed(SettingsChange(row: .translationModel, index: 1)), "Return goes to the next that can be picked")
        XCTAssertEqual(panel.key(.activate), .changed(SettingsChange(row: .translationModel, index: 0)), "and wraps over the dimmed one")
        XCTAssertFalse(panel.stops.contains(.row(g)))
        XCTAssertTrue(panel.stops.contains(.row(t)))
        XCTAssertNil(panel.parts().first { $0.rect == panel.controlRect(g) })
        XCTAssertEqual(panel.click(.segment(index(.speechModel, in: rows), 2)), .changed(SettingsChange(row: .speechModel, index: 2)))
    }

    /// A hint is shown whole: a line of its own for each line of its text, and a long one wraps and grows the row.
    func testAHintIsShownWholeAndTheRowGrowsWithIt() {
        let one = SettingsRow(id: .translationModel, label: "x", hint: "a", control: .segmented(options: ["1", "2"], selected: 0))
        XCTAssertEqual(one.hintHeight, 18)
        let row = SettingsRow(id: .translationModel, label: "x", hint: "a\nb", control: .segmented(options: ["1", "2"], selected: 0))
        XCTAssertGreaterThan(row.hintHeight, one.hintHeight)
        XCTAssertEqual(row.height, Theme.settingsRowH + row.hintHeight)
        let long = SettingsRow(
            id: .translationModel, label: "x", hint: String(repeating: "word ", count: 80), control: .segmented(options: ["1", "2"], selected: 0))
        XCTAssertGreaterThan(long.hintHeight, 3 * 18)
        XCTAssertEqual(long.height, Theme.settingsRowH + long.hintHeight)
        let toggle = SettingsRow(id: .rememberRecent, label: "x", hint: String(repeating: "word ", count: 80), control: .toggle(on: false))
        XCTAssertGreaterThan(toggle.height, Theme.settingsSwitchRowH)
        XCTAssertEqual(toggle.height, 29 + toggle.hintHeight + 12)
        let panel = SettingsPanelModel(rows: [long, one], height: 600)
        XCTAssertEqual(panel.rowTop(1), panel.rowTop(0) + long.height)
        XCTAssertEqual(panel.controlRect(0).minY, panel.rowTop(0) + 25 + long.hintHeight)
        XCTAssertEqual(SettingsRow(id: .translationModel, label: "x", hint: nil, control: .info(value: "v")).height, Theme.settingsRowH)
    }

    /// The automatic translation switch follows the translation model row, shows its hint, and maps both values.
    func testTheAutomaticTranslationSwitchFollowsTheModelAndMapsBothValues() {
        var s = settings()
        let rows = SettingsRows.rows(for: s, hardware: apple16)
        let i = index(.translateAuto, in: rows)
        XCTAssertEqual(i, index(.translationModel, in: rows) + 1)
        XCTAssertEqual(rows[i].control, .toggle(on: false))
        XCTAssertEqual(rows[i].label, Strings.text(.settingTranslateAuto))
        XCTAssertEqual(rows[i].hint, Strings.text(.settingTranslateAutoHint))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 1), to: &s))
        XCTAssertTrue(s.translateAuto)
        XCTAssertEqual(SettingsRows.rows(for: s, hardware: apple16)[i].control, .toggle(on: true))
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 1), to: &s), "nothing changed")
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 0), to: &s))
        XCTAssertFalse(s.translateAuto)
        XCTAssertFalse(s.translateNeverAsk, "the switch leaves the other setting alone")
        var panel = SettingsPanelModel(rows: rows, height: 900)
        XCTAssertEqual(panel.click(.toggle(i)), .changed(SettingsChange(row: .translateAuto, index: 1)))
    }

    /// The save-next-to-the-video switch follows the automatic translation switch, is on by default and maps both values.
    func testTheSaveSubtitlesSwitchFollowsAutomaticTranslationAndMapsBothValues() {
        var s = settings()
        let rows = SettingsRows.rows(for: s, hardware: apple16)
        let i = index(.saveSubtitles, in: rows)
        XCTAssertEqual(i, index(.translateAuto, in: rows) + 1)
        XCTAssertEqual(rows[i].control, .toggle(on: true))
        XCTAssertEqual(rows[i].label, Strings.text(.settingSaveSubtitles))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .saveSubtitles, index: 0), to: &s))
        XCTAssertFalse(s.saveSubtitlesNextToVideo)
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .saveSubtitles, index: 0), to: &s), "nothing changed")
    }

    /// An action row has its button at the right end (38% of the control, at most 150 points) and pressing it reports a change.
    func testAnActionRowIsPressedLikeAButton() {
        let rows = SettingsRows.rows(for: settings(), speechBytes: 1_000_000)
        var panel = SettingsPanelModel(rows: rows, height: 900)
        let i = index(.speechSpace, in: rows)
        let button = SettingsPanelModel.actionButton(panel.controlRect(i))
        XCTAssertEqual(button.width, min(panel.controlRect(i).width * 0.38, 150))
        XCTAssertEqual(button.maxX, panel.controlRect(i).maxX)
        XCTAssertEqual(panel.parts().first { $0.part == .action(i) }?.rect, button)
        XCTAssertEqual(panel.click(.action(i)), .changed(SettingsChange(row: .speechSpace, index: 1)))
        // The arrow keys only move through the rows; Return presses the button.
        panel.focus = .row(i)
        XCTAssertEqual(panel.key(.right), .none)
        XCTAssertEqual(panel.key(.activate), .changed(SettingsChange(row: .speechSpace, index: 1)))
    }

    /// The groups of the Windows panel, in its order, with a title on the first row of each.
    func testRowsAreInTheGroupsOfTheWindowsPanel() {
        let rows = SettingsRows.rows(for: settings())
        XCTAssertEqual(rows.map(\.id), [
            .rememberPosition, .rememberRecent, .hardwareDecoding, .seekStep, .skipIntro, .autoNextEpisode, .slideshowInterval, .castQuality,
            .audioLanguage, .clearerDialogue, .audioPassthrough, .volumeStep,
            .subtitleLanguage, .subtitleMode, .subtitleSize, .subtitleBackground,
            .speechModel, .graphicsCard, .translationModel, .translateAuto, .saveSubtitles, .speechSpace,
            .uiLanguage, .windowSize,
        ])
        XCTAssertEqual(rows.compactMap(\.id.heading), [.menuPlayback, .menuAudio, .menuSubtitles, .shortcutsWindow])
        // A title takes room above its row; the rows keep their own height (a hint adds a line to a stepper row).
        let p = SettingsPanelModel(rows: rows, height: 700)
        let playback = index(.rememberPosition, in: rows), recent = index(.rememberRecent, in: rows)
        XCTAssertEqual(p.rowTop(playback), Theme.settingsHeaderH + 30)
        XCTAssertEqual(p.rowTop(recent) - p.rowTop(playback), Theme.settingsSwitchRowH)
        let audio = index(.audioLanguage, in: rows), cast = index(.castQuality, in: rows), seek = index(.slideshowInterval, in: rows)
        XCTAssertEqual(p.rowTop(cast) - p.rowTop(seek), rows[seek].height)
        XCTAssertEqual(p.rowTop(audio) - p.rowTop(cast), rows[cast].height + 30)
        let window = index(.windowSize, in: rows)
        XCTAssertEqual(rows[window].height, Theme.settingsRowH + 18, "the hint of the window size takes a line")
        XCTAssertEqual(p.controlRect(window).minY - (p.rowTop(window) - p.scroll), 25 + 18)
    }

    func testNewOptionsRoundTripThroughTheSettings() {
        var s = settings()
        for (row, index) in [(SettingsRowID.subtitleSize, 3), (.subtitleBackground, 1), (.rememberRecent, 0), (.clearerDialogue, 1)] {
            XCTAssertTrue(SettingsRows.apply(SettingsChange(row: row, index: index), to: &s))
        }
        XCTAssertEqual(s.subtitleScale, .extraLarge)
        XCTAssertTrue(s.subtitleBackground)
        XCTAssertFalse(s.rememberRecent)
        XCTAssertTrue(s.clearerDialogue)
        let rows = SettingsRows.rows(for: s)
        func row(_ id: SettingsRowID) -> SettingsRow { rows[index(id, in: rows)] }
        XCTAssertEqual(row(.subtitleSize).selectedLabel, Strings.text(.subtitleExtraLarge))
        XCTAssertEqual(row(.subtitleBackground).selected, 1)
        XCTAssertEqual(row(.rememberRecent).selected, 0)
        XCTAssertEqual(row(.clearerDialogue).selected, 1)
        XCTAssertEqual(row(.rememberRecent).hint, Strings.text(.rememberRecentHint))
    }

    func testUnknownLanguageIsKeptAndListedFirst() {
        var s = settings { $0.audioLanguages = ["sv", "en"] }
        let rows = SettingsRows.rows(for: s)
        guard case .stepper(let options, let selected) = rows[index(.audioLanguage, in: rows)].control else { return XCTFail("a stepper") }
        XCTAssertEqual(selected, 0)
        XCTAssertEqual(options[0], "Svedese")
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .audioLanguage, index: 1), to: &s))
        XCTAssertEqual(s.audioLanguages, ["it", "sv", "en"])
    }

    /// A saved model this Mac cannot run shows as Automatic: choosing Automatic replaces it.
    func testChoosingTheShownValueReplacesASavedOneThatCannotRun() {
        var s = settings { $0.speechModel = .accurate }
        let rows = SettingsRows.rows(for: s, hardware: intel)
        let i = index(.speechModel, in: rows)
        var panel = SettingsPanelModel(rows: rows, height: 900)
        XCTAssertEqual(panel.click(.segment(i, 0)), .changed(SettingsChange(row: .speechModel, index: 0)))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .speechModel, index: 0), to: &s))
        XCTAssertEqual(s.speechModel, .auto)
        XCTAssertEqual(panel.click(.segment(i, 0)), .none, "it is the saved one now")
    }

    func testLanguageChoiceGoesFirstAndNessunaClears() {
        var s = settings { $0.subtitleLanguages = ["it", "en"] }
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .subtitleLanguage, index: 1), to: &s))
        XCTAssertEqual(s.subtitleLanguages, ["en", "it"])
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .subtitleLanguage, index: preferredLanguages().count), to: &s))
        XCTAssertEqual(s.subtitleLanguages, [])
    }

    func testChangesAreWrittenToTheSettings() {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .seekStep, index: 1), to: &s))
        XCTAssertEqual(s.seekStepSecs, 10)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .volumeStep, index: 2), to: &s))
        XCTAssertEqual(s.volumeStep, 10)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .subtitleMode, index: 2), to: &s))
        XCTAssertEqual(s.subtitleMode, .off)
        for (index, size) in [WindowSize.half, .original, .double, .custom].enumerated() {
            s.windowSize = index == 1 ? .custom : .original
            XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .windowSize, index: index), to: &s))
            XCTAssertEqual(s.windowSize, size)
        }
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .hardwareDecoding, index: 0), to: &s))
        XCTAssertFalse(s.hardwareDecoding)
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .hardwareDecoding, index: 0), to: &s))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .audioLanguage, index: 3), to: &s))
        XCTAssertEqual(s.audioLanguages[0], "de")
    }

    func testKeyboardMovesFocusAndChangesValues() {
        var p = panel()
        let last = p.rows.count - 1
        XCTAssertEqual(p.focus, .row(0))
        XCTAssertEqual(p.key(.down), .none)
        XCTAssertEqual(p.focus, .row(1))
        _ = p.key(.tab(backwards: true)); _ = p.key(.tab(backwards: true))
        XCTAssertEqual(p.focus, .close)
        _ = p.key(.tab(backwards: true))
        XCTAssertEqual(p.focus, .row(last))
        let volume = index(.volumeStep, in: p.rows)
        p.focus = .row(volume)
        XCTAssertEqual(p.key(.left), .changed(SettingsChange(row: .volumeStep, index: 0)))
        XCTAssertEqual(p.key(.left), .none)
        p.focus = .row(index(.rememberPosition, in: p.rows))
        XCTAssertEqual(p.key(.activate), .changed(SettingsChange(row: .rememberPosition, index: 0)))
        XCTAssertEqual(p.key(.right), .changed(SettingsChange(row: .rememberPosition, index: 1)))
        p.focus = .close
        XCTAssertEqual(p.key(.activate), .close)
        XCTAssertTrue(p.focusVisible)
    }

    func testSteppersWrapAndTheMouseHidesTheFocusRing() {
        var p = panel()
        p.focusVisible = true
        let audio = index(.audioLanguage, in: p.rows), mode = index(.subtitleMode, in: p.rows)
        let last = p.rows[audio].optionCount - 1
        XCTAssertEqual(p.click(.previous(audio)), .changed(SettingsChange(row: .audioLanguage, index: last)))
        XCTAssertFalse(p.focusVisible)
        XCTAssertEqual(p.click(.next(audio)), .changed(SettingsChange(row: .audioLanguage, index: 0)))
        XCTAssertEqual(p.click(.segment(mode, 2)), .changed(SettingsChange(row: .subtitleMode, index: 2)))
        XCTAssertEqual(p.click(.segment(mode, 2)), .none)
        XCTAssertEqual(p.click(.close), .close)
    }

    func testHitTestingFollowsTheScrollAndIgnoresRowsUnderTheHeader() {
        var p = panel(height: 420)
        let seek = index(.seekStep, in: p.rows)
        let seg = p.parts().first { $0.part == .segment(seek, 1) }!.rect
        XCTAssertEqual(p.hit(seg.midX, seg.midY), .segment(seek, 1))
        XCTAssertGreaterThan(p.maxScroll, 100)
        p.scrollBy(30)
        XCTAssertEqual(p.hit(seg.midX, seg.midY - p.scroll), .segment(seek, 1))
        XCTAssertNil(p.hit(seg.midX, seg.midY))
        p.scrollBy(seg.midY - p.scroll - Theme.settingsHeaderH + 4)
        XCTAssertNil(p.hit(seg.midX, seg.midY - p.scroll))
        let close = SettingsPanelModel.closeRect
        XCTAssertEqual(p.hit(close.minX + 4, close.minY + 4), .close)
        p.scrollBy(-1000)
        XCTAssertEqual(p.scroll, 0)
    }

    func testFocusingAHiddenRowScrollsItIntoView() {
        var p = panel(height: 300)
        for _ in 0..<6 { _ = p.key(.down) }
        guard case .row(let i) = p.focus else { return XCTFail("a row has the focus") }
        let r = p.controlRect(i)
        XCTAssertGreaterThanOrEqual(r.minY, Theme.settingsHeaderH)
        XCTAssertLessThanOrEqual(r.maxY, 300)
    }

    func testPanelNarrowsTheVideoAreaAndKeepsTheBarUsable() {
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 0), 1000)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 1), 1000 - 372)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 0.5), 1000 - 186)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 300, progress: 1), 0)
        XCTAssertEqual(SettingsLayout.barDim(progress: 1), 0.42, accuracy: 1e-9)
        XCTAssertEqual(SettingsLayout.emptyDim(progress: 1), 0.5, accuracy: 1e-9)
    }

    func testPanelSitsOnTheRightWithAnInset() {
        let f = SettingsLayout.panelFrame(client: CGSize(width: 1000, height: 600))
        XCTAssertEqual(f, CGRect(x: 628, y: 12, width: 360, height: 576))
        XCTAssertEqual(SettingsLayout.slide(progress: 1), 0, accuracy: 1e-9)
        XCTAssertEqual(SettingsLayout.slide(progress: 0), 30, accuracy: 1e-9)
    }
}

/// The rows of a settings panel for the default settings, as the panel tests need them.
private func defaultPanelRows() -> [SettingsRow] {
    SettingsRows.rows(for: Settings(
        audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
        volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
        hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
        autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
        speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause))
}

/// The painted view in a real (offscreen) window: points and accessibility frames agree with the model.
@MainActor
final class SettingsGeometryTests: XCTestCase {
    private func makeWindow() -> (NSWindow, SettingsPanelView) {
        let rows = defaultPanelRows()
        // The window's content view is not flipped: the panel sits 12 from the top and the right.
        return mountTestPanel(SettingsPanelView(model: SettingsPanelModel(rows: rows, height: 776)))
    }

    func testAPointInARowIsThatRowInPanelSpace() throws {
        let (window, panel) = makeWindow()
        // The next chevron of the audio language row, which starts below the visible part of the panel.
        panel.model.scrollBy(100)
        let row = panel.model.rows.firstIndex { $0.id == .audioLanguage }!
        let chevron = panel.model.controlRect(row)
        let target = NSPoint(x: chevron.maxX - 20, y: chevron.midY)
        // The panel sits 12 from the top of the window: panel space is flipped, window space is not.
        let inWindow = NSPoint(x: panel.frame.minX + target.x, y: window.contentView!.bounds.height - 12 - target.y)
        let local = panel.content.convert(inWindow, from: nil)
        XCTAssertEqual(local.x, target.x, accuracy: 0.5)
        XCTAssertEqual(local.y, target.y, accuracy: 0.5)
        XCTAssertEqual(panel.model.hit(local.x, local.y), .next(row))
    }

    func testAccessibilityFramesAreNotMirrored() throws {
        let (window, panel) = makeWindow()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let top = window.frame.maxY - window.frame.height + window.contentView!.bounds.height  // top edge of the content, screen
        let close = try XCTUnwrap(children.first { $0.accessibilityLabel() == Strings.settingsClose })
        // The close button is drawn 18 below the top of the panel, which is 12 below the window's top.
        XCTAssertEqual(top - close.accessibilityFrame().maxY, 12 + 18, accuracy: 1)
        let volume = try XCTUnwrap(children.first { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.text(.settingVolumeStep)) })
        XCTAssertGreaterThan(close.accessibilityFrame().minY, volume.accessibilityFrame().maxY, "title row above the last row")
    }
}

@MainActor
final class SettingsAccessibilityAndClickTests: XCTestCase {
    private func makePanel() -> (NSWindow, SettingsPanelView, () -> [SettingsOutcome]) {
        let rows = defaultPanelRows()
        let (window, panel) = mountTestPanel(SettingsPanelView(model: SettingsPanelModel(rows: rows, height: 776)))
        return (window, panel, recordPanelOutcomes(of: panel, \.onOutcome))
    }

    private func event(_ type: NSEvent.EventType, _ window: NSWindow, at point: NSPoint) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testChevronsAreOwnEnabledButtonsAndTheValueIsText() throws {
        let (_, panel, _) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let audio = children.filter { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.text(.settingAudioLanguage)) }
        XCTAssertEqual(audio.count, 3)
        let previous = try XCTUnwrap(audio.first { $0.accessibilityLabel()!.hasSuffix(Strings.previousValue) })
        let next = try XCTUnwrap(audio.first { $0.accessibilityLabel()!.hasSuffix(Strings.nextValue) })
        let value = try XCTUnwrap(audio.first { $0.accessibilityRole() == .staticText })
        XCTAssertEqual(previous.accessibilityFrame().width, 40, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityFrame().width, 40, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityFrame().minX - value.accessibilityFrame().maxX, 0, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityRole(), .button)
        XCTAssertTrue(previous.isAccessibilityEnabled() && next.isAccessibilityEnabled())
        XCTAssertEqual(value.accessibilityValue() as? String, "Italiano")
        // Pressing through accessibility steps the value, like the pointer does.
        XCTAssertTrue(next.accessibilityPerformPress())
        let audioRow = panel.model.rows.firstIndex { $0.id == .audioLanguage }!
        XCTAssertEqual(panel.model.rows[audioRow].selectedLabel, "Inglese")
    }

    func testClickingAChevronChangesTheValueAndNeverClosesThePanel() throws {
        let (window, panel, outcomes) = makePanel()
        // The next chevron of the audio language row, which starts below the visible part of the panel.
        panel.model.scrollBy(100)
        let row = panel.model.rows.firstIndex { $0.id == .audioLanguage }!
        let chevron = panel.model.controlRect(row)
        let point = NSPoint(x: panel.frame.minX + chevron.maxX - 20, y: window.contentView!.bounds.height - 12 - chevron.midY)
        for expected in ["Inglese", "Francese"] {
            panel.content.mouseDown(with: event(.leftMouseDown, window, at: point))
            panel.content.mouseUp(with: event(.leftMouseUp, window, at: point))
            XCTAssertEqual(panel.model.rows[row].selectedLabel, expected)
        }
        XCTAssertEqual(outcomes().count, 2)
        XCTAssertFalse(outcomes().contains(.close))
        XCTAssertNotNil(panel.superview)
        XCTAssertFalse(panel.isHidden)
    }
}

extension SettingsModelTests {
    func testTheRowOffersTheIntervalsAndRoundTripsEachOne() {
        for (index, secs) in ([2, 3, 5, 10, 20, 30, 60] as [UInt32]).enumerated() {
            var s = settings()
            _ = SettingsRows.apply(SettingsChange(row: .slideshowInterval, index: index), to: &s)
            XCTAssertEqual(s.slideshowIntervalSecs, secs)
            let row = SettingsRows.rows(for: s).first { $0.id == .slideshowInterval }
            XCTAssertEqual(row?.selected, index)
        }
    }

    func testAnUnlistedValueIsShownAsItIsAndSteppingMovesToTheNextPreset() {
        var s = settings()
        s.slideshowIntervalSecs = 15
        let row = SettingsRows.rows(for: s).first { $0.id == .slideshowInterval }
        guard case .stepper(let options, let selected)? = row?.control else { return XCTFail("a stepper") }
        XCTAssertEqual(options.count, 8)
        XCTAssertEqual(selected, 4)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .slideshowInterval, index: 5), to: &s))
        XCTAssertEqual(s.slideshowIntervalSecs, 20)
    }
}
