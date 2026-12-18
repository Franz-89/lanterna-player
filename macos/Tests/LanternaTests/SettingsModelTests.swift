import LanternaCore
import XCTest
@testable import Lanterna

final class SettingsModelTests: XCTestCase {
    private func settings(_ edit: (inout Settings) -> Void = { _ in }) -> Settings {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, volume: 100, rememberPosition: true,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [])
        edit(&s)
        return s
    }

    private func panel(height: CGFloat = 700) -> SettingsPanelModel {
        SettingsPanelModel(rows: SettingsRows.rows(for: settings()), height: height)
    }

    func testRowsReflectTheSettings() {
        let rows = SettingsRows.rows(for: settings {
            $0.audioLanguages = ["fr", "en"]; $0.subtitleLanguages = []; $0.subtitleMode = .always
            $0.rememberPosition = false; $0.seekStepSecs = 10; $0.volumeStep = 2
        })
        XCTAssertEqual(rows.map(\.id), SettingsRowID.allCases)
        XCTAssertEqual(rows[0].selectedLabel, Strings.settingUiLanguageAuto)
        XCTAssertEqual(rows[1].selectedLabel, "Francese")
        XCTAssertEqual(rows[2].selectedLabel, Strings.noLanguage)
        XCTAssertEqual(rows[3].selected, 1)
        XCTAssertEqual(rows[4].selected, 0)
        XCTAssertEqual(rows[6].selectedLabel, Strings.windowSizeOriginal)
        XCTAssertEqual(rows[7].selectedLabel, "10 s")
        XCTAssertEqual(rows[8].selectedLabel, "2 %")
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
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, volume: 100, rememberPosition: true,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [])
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
        XCTAssertEqual(p.focus, .row(0))
        XCTAssertEqual(p.key(.down), .none)
        XCTAssertEqual(p.focus, .row(1))
        _ = p.key(.tab(backwards: true)); _ = p.key(.tab(backwards: true))
        XCTAssertEqual(p.focus, .close)
        _ = p.key(.tab(backwards: true))
        XCTAssertEqual(p.focus, .row(9))
        XCTAssertEqual(p.key(.right), .changed(SettingsChange(row: .castQuality, index: 1)))
        XCTAssertEqual(p.key(.left), .changed(SettingsChange(row: .castQuality, index: 0)))
        XCTAssertEqual(p.key(.left), .none)
        p.focus = .row(4)
        XCTAssertEqual(p.key(.activate), .changed(SettingsChange(row: .rememberPosition, index: 0)))
        XCTAssertEqual(p.key(.right), .changed(SettingsChange(row: .rememberPosition, index: 1)))
        p.focus = .close
        XCTAssertEqual(p.key(.activate), .close)
        XCTAssertTrue(p.focusVisible)
    }

    func testSteppersWrapAndTheMouseHidesTheFocusRing() {
        var p = panel()
        p.focusVisible = true
        let last = p.rows[1].optionCount - 1
        XCTAssertEqual(p.click(.previous(1)), .changed(SettingsChange(row: .audioLanguage, index: last)))
        XCTAssertFalse(p.focusVisible)
        XCTAssertEqual(p.click(.next(1)), .changed(SettingsChange(row: .audioLanguage, index: 0)))
        XCTAssertEqual(p.click(.segment(3, 2)), .changed(SettingsChange(row: .subtitleMode, index: 2)))
        XCTAssertEqual(p.click(.segment(3, 2)), .none)
        XCTAssertEqual(p.click(.close), .close)
    }

    func testHitTestingFollowsTheScrollAndIgnoresRowsUnderTheHeader() {
        var p = panel(height: 420)
        let seg = p.parts().first { $0.part == .segment(3, 1) }!.rect
        XCTAssertEqual(p.hit(seg.midX, seg.midY), .segment(3, 1))
        XCTAssertGreaterThan(p.maxScroll, 100)
        p.scrollBy(30)
        XCTAssertEqual(p.hit(seg.midX, seg.midY - p.scroll), .segment(3, 1))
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
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, volume: 100, rememberPosition: true,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: []))
        let panel = SettingsPanelView(model: SettingsPanelModel(rows: rows, height: 776))
        // The window's content view is not flipped: the panel sits 12 from the top and the right.
        panel.frame = NSRect(x: 1000 - 372, y: 12, width: 360, height: 776)
        window.contentView!.addSubview(panel)
        panel.layoutSubtreeIfNeeded()
        return (window, panel)
    }

    func testAPointInTheTopRowIsThatRowInPanelSpace() throws {
        let (window, panel) = makeWindow()
        // The next chevron of the first row: 132 from the top of the window, 313 from the left of the panel.
        let inWindow = NSPoint(x: panel.frame.minX + 313, y: window.contentView!.bounds.height - 132)
        let local = panel.content.convert(inWindow, from: nil)
        XCTAssertEqual(local.x, 313, accuracy: 0.5)
        XCTAssertEqual(local.y, 120, accuracy: 0.5)
        XCTAssertEqual(panel.model.hit(local.x, local.y), .next(0))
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
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, volume: 100, rememberPosition: true,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: []))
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
        XCTAssertEqual(panel.model.rows[1].selectedLabel, "Inglese")
    }

    func testClickingAChevronChangesTheValueAndNeverClosesThePanel() throws {
        let (window, panel, outcomes) = makePanel()
        // The next chevron of the first row: 132 from the top of the window, 313 from the left of the panel.
        let point = NSPoint(x: panel.frame.minX + 313, y: window.contentView!.bounds.height - 132)
        for expected in ["Italiano", "English"] {
            panel.content.mouseDown(with: event(.leftMouseDown, window, at: point))
            panel.content.mouseUp(with: event(.leftMouseUp, window, at: point))
            XCTAssertEqual(panel.model.rows[0].selectedLabel, expected)
        }
        XCTAssertEqual(outcomes().count, 2)
        XCTAssertFalse(outcomes().contains(.close))
        XCTAssertNotNil(panel.superview)
        XCTAssertFalse(panel.isHidden)
    }
}
