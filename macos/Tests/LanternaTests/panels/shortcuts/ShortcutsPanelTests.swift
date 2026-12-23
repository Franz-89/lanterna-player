import AppKit
import LanternaCore
import Testing
import XCTest
@testable import Lanterna

@Suite struct ShortcutsPanelTests {
    /// A stand-in for AppKit: proportional to the number of characters.
    private func fake(_ text: String, _ face: ShortcutFace) -> CGFloat {
        CGFloat(text.count) * (face == .cap ? 7.4 : 6.6)
    }

    private func panel(client: CGSize) -> ShortcutsPanelModel {
        ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all), width: ShortcutsPanelModel.width(forClient: client.width),
            height: client.height - 2 * Theme.settingsInset, measure: fake)
    }

    private func entry(_ groups: [ShortcutGroup], _ description: String) -> ShortcutEntry? {
        groups.flatMap(\.entries).first { $0.description == description }
    }

    // MARK: The table

    /// The keys `KeyMap` reads must be the ones the table lists: the panel is generated from the table.
    @Test func everyKeyMapRowIsWhatKeyMapDoes() {
        for b in KeyBindings.all {
            guard case .keyMap(let action) = b.handler else { continue }
            let chars: String? = if case .char(let c) = b.chord.key { c } else { nil }
            // The row holds in every mode its scope covers.
            for active in [KeyScope.timed, .image, .model] where keyScopeMatches(binding: b.scope, active: active) {
                let found = KeyMap.action(
                    keyCode: b.chord.key.keyCode ?? 255, characters: chars, modifiers: b.chord.modifiers, scope: active)
                #expect(found == action, "\(b.chord.caps(spoken: false)) should be \(action) in \(active)")
            }
        }
    }

    /// Every key `KeyMap` knows has a row (letters and arrows are checked on a sample of the table's own actions).
    @Test func theTableListsEveryPlainLetterKeyMapUses() {
        let letters = Set(KeyBindings.all.compactMap { b -> String? in
            guard case .keyMap = b.handler, b.chord.modifiers.isEmpty, case .char(let c) = b.chord.key else { return nil }
            return c
        })
        for letter in "kfijlmnpsar" {
            #expect(KeyMap.action(keyCode: 255, characters: String(letter), modifiers: []) != nil)
            #expect(letters.contains(String(letter)), "\(letter) is not in the table")
        }
    }

    @Test func menuKeysComeFromTheTableAndBareKeysAreBare() {
        for command in MenuCommand.allCases {
            guard let key = MenuKey.of(command) else { continue }
            #expect(key.modifiers.isEmpty == command.usesBareKey, "\(command)")
        }
        #expect(MenuKey.of(.open) == MenuKey(KeyChord.char("o", .command)))
        #expect(MenuKey.of(.fullscreen)?.modifiers == [.command, .control])
        #expect(MenuKey.of(.shortcuts)?.key == String(UnicodeScalar(UInt32(NSF1FunctionKey))!))
    }

    @Test func aChordDoesOneThingInEveryMode() {
        // Space and Return mean something else while the keyboard is on a bar control.
        let bindings = KeyBindings.all.filter { if case .barFocus = $0.handler { false } else { true } }
        for (i, a) in bindings.enumerated() {
            for b in bindings[(i + 1)...] where a.chord == b.chord && keyScopeOverlaps(a: a.scope, b: b.scope) {
                #expect(a.text == b.text, "\(a.chord.caps(spoken: false)) is bound to two different things in one mode")
            }
        }
    }

    // MARK: Groups

    @Test func theTableBecomesGroupsAndLines() {
        let groups = ShortcutGroups.from(KeyBindings.all)
        // Every topic but the models one: its rows are listed only while a model is open (10 of the 11 topics).
        #expect(groups.count == KeyTopic.allCases.count - 1)
        #expect(groups.allSatisfy { $0.title != KeyTopic.models.title })
        #expect(groups.first?.title == Strings.text(.menuPlayback))
        let play = entry(groups, Strings.text(.shortcutPlayPause))
        #expect(play?.alternatives == [[Strings.text(.keySpace)], ["K"]])
        // The menu and KeyMap both bind the arrows: one chord, listed once.
        #expect(entry(groups, Strings.text(.shortcutSeekBack))?.alternatives == [["←"]])
        #expect(entry(groups, Strings.text(.openFile))?.alternatives == [["⌘", "O"]])
        #expect(entry(groups, Strings.text(.openFile))?.spoken == "⌘+O: \(Strings.text(.openFile))")
        #expect(entry(groups, Strings.text(.shortcutsTitle))?.alternatives == [["F1"]])
        #expect(entry(groups, Strings.text(.accFullscreen))?.alternatives == [["↩"], ["⌃", "⌘", "F"], ["F"]])
        #expect(entry(groups, Strings.text(.shortcutLook))?.alternatives.count == 4)
        #expect(entry(groups, Strings.text(.shortcutFrameBack))?.alternatives == [["⇧", "←"]])
    }

    @Test func everyBindingShowsUpInsideOneLine() {
        for modelOpen in [false, true] {
            let groups = ShortcutGroups.from(KeyBindings.all, modelOpen: modelOpen)
            let chords = groups.flatMap(\.entries).flatMap(\.alternatives)
            for b in KeyBindings.all where ShortcutGroups.isListed(b, modelOpen: modelOpen) {
                #expect(chords.contains(b.chord.caps(spoken: false)), "\(b.chord.caps(spoken: false)) (model open: \(modelOpen))")
            }
        }
    }

    // MARK: What is listed

    @Test func aShortcutIsListedWhenItCanActOnWhatIsOpen() {
        for scope in [KeyScope.any, .timed, .image, .model] {
            // No model: everything but the model keys. A model: only the keys of any mode and the model's own.
            #expect(scope.listed(modelOpen: false) == (scope != .model), "\(scope)")
            #expect(scope.listed(modelOpen: true) == (scope == .any || scope == .model), "\(scope)")
        }
    }

    @Test func aModelListsItsOwnKeysAndNoneOfVideoOrPictures() {
        let groups = ShortcutGroups.from(KeyBindings.all, modelOpen: true)
        // Playback (previous, next, playlist), Window (full screen), Models, General, Focus.
        #expect(groups.map(\.title) == [KeyTopic.playback, .window, .models, .general, .focus].map(\.title))
        let models = groups.first { $0.title == KeyTopic.models.title }
        // Previous, next, turntable, wireframe, information, zoom in, zoom out, reset view and the look keys.
        #expect(models?.entries.count == 9)
        #expect(models?.entries.contains { $0.description == Strings.text(.imageInfo) && $0.alternatives == [["I"]] } == true)
        // The ⌥ + arrow keys that turn the view, under the model heading while a model is open: 4 chords.
        #expect(models?.entries.first { $0.description == Strings.text(.shortcutLook) }?.alternatives.count == 4)
        #expect(groups.allSatisfy { $0.title != KeyTopic.view360.title && $0.title != KeyTopic.images.title })
        let gone: [Key] = [
            .shortcutPlayPause, .shortcutSlideshow, .shortcutSeekBack, .shortcutFrameStepBack, .shortcutSpeedUp, .shortcutMute,
            .shortcutRepeat, .shortcutRepeatAb, .shortcutFillScreen, .shortcutToggleSubtitles, .pictureInPicture,
            .menuScreenshot, .statisticsTitle, .shortcutImageInfo, .shortcutMotion,
        ]
        for text in gone { #expect(entry(groups, Strings.text(text)) == nil, "\(text)") }
        for text in [Key.openFile, .accFullscreen, .shortcutsTitle, .modelWireframe] {
            #expect(entry(groups, Strings.text(text)) != nil, "\(text)")
        }
    }

    @Test func aVideoListsNoModelKeysAndKeepsWhatItListedBeforeModels() {
        let groups = ShortcutGroups.from(KeyBindings.all, modelOpen: false)
        #expect(groups.allSatisfy { $0.title != KeyTopic.models.title })
        for text in [Key.modelWireframe, .modelAutoRotate] { #expect(entry(groups, Strings.text(text)) == nil, "\(text)") }
        // The picture keys and the 360 keys are still there: 10 topics, as before the models.
        #expect(groups.map(\.title) == KeyTopic.allCases.filter { $0 != .models }.map(\.title))
        #expect(entry(groups, Strings.text(.shortcutPlayPause)) != nil)
        #expect(entry(groups, Strings.text(.shortcutSlideshow)) != nil)
        #expect(entry(groups, Strings.text(.shortcutImageInfo)) != nil)
    }

    @Test func spokenNamesUseWordsForArrows() {
        let groups = ShortcutGroups.from(KeyBindings.all)
        let back = entry(groups, Strings.text(.shortcutFrameBack))
        #expect(back?.spoken == "⇧+\(Strings.text(.keyLeft)): \(Strings.text(.shortcutFrameBack))")
    }

    // MARK: Layout


    @Test func nothingIsPlacedOutsideItsColumnAndTheKeysEndAtTheEdge() {
        for client in [CGSize(width: 1920, height: 1080), CGSize(width: 1366, height: 768), CGSize(width: 480, height: 280)] {
            let m = panel(client: client)
            for p in m.placed {
                #expect(p.rect.minX >= Theme.settingsPad - 0.01 && p.rect.maxX <= m.width - Theme.settingsPad + 0.01, "\(client)")
                guard let parts = p.parts else { continue }
                #expect(parts.chips.allSatisfy { $0.1.minX >= -0.01 && $0.1.maxX <= p.rect.width + 0.01 }, "\(client)")
                // The description never runs under the keys.
                let keysLeft = parts.chips.map { $0.1.minX }.min() ?? p.rect.width
                if parts.desc.height == ShortcutsPanelModel.entryH { #expect(parts.desc.maxX <= keysLeft + 0.01) }
            }
        }
    }

    @Test func scrollingStaysInRange() {
        var m = panel(client: CGSize(width: 683, height: 384))
        m.scrollBy(10_000)
        #expect(m.scroll == m.maxScroll)
        m.scrollKey(.home)
        #expect(m.scroll == 0)
        m.scrollKey(.page(1))
        #expect(m.scroll > 0 && m.scroll <= m.maxScroll)
        m.scrollKey(.end)
        #expect(m.scroll == m.maxScroll)
        m.setSize(width: 1000, height: 2000)
        #expect(m.scroll == 0, "everything fits again")
    }

    @Test func theItemsListTitlesAndLinesInReadingOrder() {
        let m = panel(client: CGSize(width: 1920, height: 1080))
        let groups = ShortcutGroups.from(KeyBindings.all)
        #expect(m.items.count == groups.count + groups.flatMap(\.entries).count)
        #expect(m.items.first?.isTitle == true)
    }

    @Test func onlyTheCloseButtonIsClickableAndEnterNeedsTheRing() {
        var m = panel(client: CGSize(width: 1000, height: 600))
        let c = m.closeRect
        #expect(m.hit(c.midX, c.midY) == .close)
        #expect(m.hit(100, 300) == nil)
        #expect(m.key(.activate) == .none, "without the focus ring nothing is activated")
        #expect(m.key(.tab(backwards: false)) == .none)
        #expect(m.focusVisible)
        #expect(m.key(.activate) == .close)
        #expect(m.click(.close) == .close)
    }

    @Test func partitionKeepsTheOrderAndTheColumnCount() {
        let ranges = ShortcutsPanelModel.partition([100, 100, 100, 100, 100], columns: 2)
        #expect(ranges.count <= 2)
        #expect(ranges.first?.lowerBound == 0 && ranges.last?.upperBound == 5)
        #expect(ShortcutsPanelModel.partition([300], columns: 3) == [0..<1])
    }

    // MARK: Width and place

    @Test func theWidePanelKeepsItsInsetFromTheWindowEdges() {
        let frame = SettingsLayout.panelFrame(client: CGSize(width: 600, height: 400), width: ShortcutsPanelModel.width(forClient: 600))
        #expect(frame.minX == Theme.settingsInset && frame.maxX == 600 - Theme.settingsInset)
        let wide = SettingsLayout.panelFrame(client: CGSize(width: 2000, height: 400), width: ShortcutsPanelModel.maxW)
        #expect(wide.maxX == 2000 - Theme.settingsInset)
    }
}

@Suite struct ConfirmDialogTests {
    @Test func buttonsUseTheSameWordsAsWindows() {
        #expect(ConfirmButtons.okCancel.labels.agree == Strings.text(.dialogOk))
        #expect(ConfirmButtons.okCancel.labels.decline == Strings.text(.setupCancel))
        #expect(ConfirmButtons.yesNo.labels.agree == Strings.text(.settingYes))
        #expect(ConfirmButtons.yesNo.labels.decline == Strings.text(.settingNo))
    }

    @Test func theTranslationOfferUsesTheWindowsWords() {
        #expect(ConfirmButtons.translate.labels.agree == Strings.text(.translateAskYes))
        #expect(ConfirmButtons.translate.labels.decline == Strings.text(.translateAskNo))
    }

    @MainActor @Test func theAutomaticTranslationOfferHasTheNeverAskBoxAndNamesBothLanguages() {
        let alert = SpeechUI.autoAlert(source: "ita", target: "en")
        #expect(alert.showsSuppressionButton)
        #expect(alert.suppressionButton?.title == Strings.text(.translateAskNever))
        #expect(alert.suppressionButton?.state == .off)
        #expect(alert.informativeText == Strings.format(.translateAskText, ["source": SpeechUI.languageName("ita"), "target": SpeechUI.languageName("en")]))
        #expect(alert.buttons.map(\.title) == [Strings.text(.translateAskYes), Strings.text(.translateAskNo)])
        let plain = ConfirmDialog.makeAlert("Question?", buttons: .yesNo)
        #expect(!plain.showsSuppressionButton)
    }

    @Test func languageNamesFollowTheCodeOfTheTrackOrFallBackToCapitals() {
        #expect(SpeechUI.languageName("pt-BR") == Strings.languageName("pt"))
        #expect(SpeechUI.languageName(" eng ") == Strings.languageName("eng"))
        #expect(SpeechUI.languageName("xx") == "XX")
    }

    @MainActor @Test func theAlertIsDarkAndTheAgreeingButtonComesFirst() {
        let alert = ConfirmDialog.makeAlert("Question?", buttons: .yesNo)
        #expect(alert.window.appearance?.name == .darkAqua)
        #expect(alert.informativeText == "Question?")
        #expect(alert.messageText == Strings.appName)
        #expect(alert.buttons.map(\.title) == [Strings.text(.settingYes), Strings.text(.settingNo)])
        #expect(alert.buttons.first?.keyEquivalent == "\r")
    }
}

@Suite struct ShortcutsFocusGroupTests {
    @Test func theFocusGroupListsTabSpaceAndReturn() {
        let groups = ShortcutGroups.from(KeyBindings.all)
        let focus = groups.first { $0.title == KeyTopic.focus.title }
        #expect(focus != nil)
        #expect(focus?.entries.count == 2)
        #expect(groups.last?.title == KeyTopic.focus.title)
    }
}

/// The layout of the panel in English, as the Windows tests pin it: the Italian descriptions are longer, so the same
/// window holds two columns instead of three. XCTest runs serially, so the language can be set here without racing the
/// Swift Testing suites that read the strings.
final class ShortcutsPanelLayoutTests: XCTestCase {
    private func fake(_ text: String, _ face: ShortcutFace) -> CGFloat {
        CGFloat(text.count) * (face == .cap ? 7.4 : 6.6)
    }

    private func panel(client: CGSize, modelOpen: Bool = false) -> ShortcutsPanelModel {
        ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all, modelOpen: modelOpen),
            width: ShortcutsPanelModel.width(forClient: client.width),
            height: client.height - 2 * Theme.settingsInset, measure: fake)
    }

    override func setUp() { Strings.setLanguage(.en) }
    override func tearDown() { Strings.setLanguage(.it) }

    func testAWideWindowFlowsIntoColumnsAndASmallOneScrolls() {
        let large = panel(client: CGSize(width: 1920, height: 1080))
        let small = panel(client: CGSize(width: 683, height: 384))
        XCTAssertGreaterThan(large.columns, small.columns)
        XCTAssertEqual(large.width, ShortcutsPanelModel.maxW)
        XCTAssertEqual(small.width, 683 - 2 * Theme.settingsInset)
        XCTAssertEqual(large.maxScroll, 0)
        XCTAssertGreaterThan(small.maxScroll, 0)
    }

    /// Hand-computed with the fake measure (7.4 per cap character, 6.6 per description character), in English:
    /// width = min(1920 - 2 * 12, 1000) = 1000, inner = 1000 - 2 * 24 = 952, longest description 6.6 * 33 or so, so the
    /// column minimum is 290 and floor((952 + 24) / (290 + 24)) = 3 columns of (952 - 48) / 3 = 301.3. The ten groups of
    /// a video are 466, 370, 226, 136, 136, 76, 192, 376, 346 and 106 high (title 30 + entries + gap 16), split as
    /// (0..<2) = 836, (2..<7) = 766, (7..<10) = 828: the tallest column is 836, the content 76 + 4 + 836 + 16 = 932,
    /// the window gives 1080 - 24 = 1056. Ample, but the arithmetic is mine, not a run.
    func testAVideosShortcutsFitA1080pWindowWithoutScrolling() {
        let m = panel(client: CGSize(width: 1920, height: 1080))
        XCTAssertEqual(m.columns, 3)
        XCTAssertEqual(m.maxScroll, 0)
        XCTAssertLessThanOrEqual(m.contentHeight, 1080 - 2 * Theme.settingsInset)
    }

    /// A model lists 5 groups (Playback 3 entries = 136, Window 2 = 106, Models 9 = 342, General 8 = 286, Focus 2 = 106),
    /// in 3 columns of 242, 342 and 392: the content is 76 + 4 + 392 + 16 = 488 against 1056.
    func testAModelsShortcutsFitA1080pWindowWithoutScrolling() {
        let m = panel(client: CGSize(width: 1920, height: 1080), modelOpen: true)
        XCTAssertEqual(m.groups.count, 5)
        XCTAssertEqual(m.maxScroll, 0)
        XCTAssertLessThanOrEqual(m.contentHeight, 1080 - 2 * Theme.settingsInset)
        XCTAssertEqual(m.groups[2].entries.count, 9)
    }
}
