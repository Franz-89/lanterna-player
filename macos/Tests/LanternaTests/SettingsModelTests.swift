import LanternaCore
import XCTest
@testable import Lanterna

final class SettingsModelTests: XCTestCase {
    private func settings(_ edit: (inout Settings) -> Void = { _ in }) -> Settings {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationEngine: .local, translationService: nil,
            translationAddress: nil, translationModel: nil, translationNotice: [], translateAuto: false, translateNeverAsk: false)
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
        XCTAssertEqual(Set(rows.map(\.id)), Set(SettingsRowID.allCases))
        func row(_ id: SettingsRowID) -> SettingsRow { rows[index(id, in: rows)] }
        XCTAssertEqual(row(.uiLanguage).selectedLabel, Strings.settingUiLanguageAuto)
        XCTAssertEqual(row(.audioLanguage).selectedLabel, "Francese")
        XCTAssertEqual(row(.subtitleLanguage).selectedLabel, Strings.noLanguage)
        XCTAssertEqual(row(.subtitleMode).selected, 1)
        XCTAssertEqual(row(.rememberPosition).selected, 0)
        XCTAssertEqual(row(.windowSize).selectedLabel, Strings.windowSizeOriginal)
        XCTAssertEqual(row(.seekStep).selectedLabel, "10 s")
        XCTAssertEqual(row(.volumeStep).selectedLabel, "2 %")
    }

    /// The speech rows: a choice of model, a choice of translation engine, and two rows with a value and a button.
    func testSpeechRowsChooseTheModelAndOfferTheButtons() {
        var s = settings()
        let rows = SettingsRows.rows(for: s, serviceSummary: "OpenAI", speechBytes: 574_041_195)
        func row(_ id: SettingsRowID) -> SettingsRow { rows[index(id, in: rows)] }
        XCTAssertEqual(row(.speechModel).selectedLabel, Strings.text(.speechModelAuto))
        XCTAssertEqual(row(.translationEngine).selectedLabel, Strings.text(.macTranslationEngineLocal))
        XCTAssertEqual(row(.translationService).control, .action(value: "OpenAI", button: Strings.text(.macTranslationServiceSetup)))
        XCTAssertEqual(
            row(.speechSpace).control,
            .action(value: Strings.format(.speechSpaceValue, ["size": "574"]), button: Strings.text(.speechSpaceDelete)))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .speechModel, index: 1), to: &s))
        XCTAssertEqual(s.speechModel, .accurate)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translationEngine, index: 1), to: &s))
        XCTAssertEqual(s.translationEngine, .online)
        // The buttons change no setting.
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .speechSpace, index: 1), to: &s))
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .translationService, index: 1), to: &s))
    }

    /// The automatic translation switch follows the service row, shows its hint, and maps both values.
    func testTheAutomaticTranslationSwitchFollowsTheServiceAndMapsBothValues() {
        var s = settings()
        let rows = SettingsRows.rows(for: s)
        let i = index(.translateAuto, in: rows)
        XCTAssertEqual(i, index(.translationService, in: rows) + 1)
        XCTAssertEqual(rows[i].control, .toggle(on: false))
        XCTAssertEqual(rows[i].label, Strings.text(.settingTranslateAuto))
        XCTAssertEqual(rows[i].hint, Strings.text(.settingTranslateAutoHint))
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 1), to: &s))
        XCTAssertTrue(s.translateAuto)
        XCTAssertEqual(SettingsRows.rows(for: s)[i].control, .toggle(on: true))
        XCTAssertFalse(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 1), to: &s), "nothing changed")
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .translateAuto, index: 0), to: &s))
        XCTAssertFalse(s.translateAuto)
        XCTAssertFalse(s.translateNeverAsk, "the switch leaves the other setting alone")
        var panel = SettingsPanelModel(rows: rows, height: 900)
        XCTAssertEqual(panel.click(.toggle(i)), .changed(SettingsChange(row: .translateAuto, index: 1)))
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
            .rememberPosition, .rememberRecent, .hardwareDecoding, .seekStep, .castQuality,
            .audioLanguage, .clearerDialogue, .volumeStep,
            .subtitleLanguage, .subtitleMode, .subtitleSize, .subtitleBackground,
            .speechModel, .translationEngine, .translationService, .translateAuto, .speechSpace,
            .uiLanguage, .windowSize,
        ])
        XCTAssertEqual(rows.compactMap(\.id.heading), [.menuPlayback, .menuAudio, .menuSubtitles, .shortcutsWindow])
        // A title takes room above its row; the rows keep their own height (a hint adds a line to a stepper row).
        let p = SettingsPanelModel(rows: rows, height: 700)
        let playback = index(.rememberPosition, in: rows), recent = index(.rememberRecent, in: rows)
        XCTAssertEqual(p.rowTop(playback), Theme.settingsHeaderH + 30)
        XCTAssertEqual(p.rowTop(recent) - p.rowTop(playback), Theme.settingsSwitchRowH)
        let audio = index(.audioLanguage, in: rows), cast = index(.castQuality, in: rows), seek = index(.seekStep, in: rows)
        XCTAssertEqual(p.rowTop(cast) - p.rowTop(seek), Theme.settingsRowH)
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
        let (options, i) = SettingsRows.languageOptions(current: "sv")
        XCTAssertEqual(i, 0)
        XCTAssertEqual(options[0], "Svedese")
        XCTAssertEqual(SettingsRows.languageChoice(list: ["sv", "en"], index: 0), ["sv", "en"])
        XCTAssertEqual(SettingsRows.languageChoice(list: ["sv", "en"], index: 1), ["it", "sv", "en"])
    }

    func testLanguageChoiceGoesFirstAndNessunaClears() {
        XCTAssertEqual(SettingsRows.languageChoice(list: ["it", "en"], index: 1), ["en", "it"])
        XCTAssertEqual(SettingsRows.languageChoice(list: ["it", "en"], index: SettingsRows.languages.count), [])
    }

    func testChangesAreWrittenToTheSettings() {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationEngine: .local, translationService: nil,
            translationAddress: nil, translationModel: nil, translationNotice: [], translateAuto: false, translateNeverAsk: false)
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
        XCTAssertEqual(SettingsLayout.barWidth(client: 1000, progress: 0), BarLayout.barWidth(clientWidth: 1000))
        XCTAssertEqual(SettingsLayout.barWidth(client: 1000, progress: 1), 628 - 32)
        // A window barely wider than the panel still gets the minimum bar.
        XCTAssertEqual(SettingsLayout.barWidth(client: 480, progress: 1), Theme.barMinW)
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

/// The painted view in a real (offscreen) window: points and accessibility frames agree with the model.
@MainActor
final class SettingsGeometryTests: XCTestCase {
    private func makeWindow() -> (NSWindow, SettingsPanelView) {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 800), styleMask: [.titled], backing: .buffered, defer: true)
        let rows = SettingsRows.rows(for: Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationEngine: .local, translationService: nil,
            translationAddress: nil, translationModel: nil, translationNotice: [], translateAuto: false, translateNeverAsk: false))
        let panel = SettingsPanelView(model: SettingsPanelModel(rows: rows, height: 776))
        // The window's content view is not flipped: the panel sits 12 from the top and the right.
        panel.frame = NSRect(x: 1000 - 372, y: 12, width: 360, height: 776)
        window.contentView!.addSubview(panel)
        panel.layoutSubtreeIfNeeded()
        return (window, panel)
    }

    func testAPointInARowIsThatRowInPanelSpace() throws {
        let (window, panel) = makeWindow()
        // The next chevron of the audio language row.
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
        let volume = try XCTUnwrap(children.first { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.settingVolumeStep) })
        XCTAssertGreaterThan(close.accessibilityFrame().minY, volume.accessibilityFrame().maxY, "title row above the last row")
    }
}

@MainActor
final class SettingsAccessibilityAndClickTests: XCTestCase {
    private func makePanel() -> (NSWindow, SettingsPanelView, () -> [SettingsOutcome]) {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 800), styleMask: [.titled], backing: .buffered, defer: true)
        let rows = SettingsRows.rows(for: Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationEngine: .local, translationService: nil,
            translationAddress: nil, translationModel: nil, translationNotice: [], translateAuto: false, translateNeverAsk: false))
        let panel = SettingsPanelView(model: SettingsPanelModel(rows: rows, height: 776))
        panel.frame = NSRect(x: 628, y: 12, width: 360, height: 776)
        window.contentView!.addSubview(panel)
        panel.layoutSubtreeIfNeeded()
        var seen: [SettingsOutcome] = []
        panel.onOutcome = { seen.append($0) }
        return (window, panel, { seen })
    }

    private func event(_ type: NSEvent.EventType, _ window: NSWindow, at point: NSPoint) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testChevronsAreOwnEnabledButtonsAndTheValueIsText() throws {
        let (_, panel, _) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let audio = children.filter { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.settingAudioLanguage) }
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
        // The next chevron of the audio language row.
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
