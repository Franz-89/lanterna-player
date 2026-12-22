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
        #expect(groups.count == KeyTopic.allCases.count)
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
        let groups = ShortcutGroups.from(KeyBindings.all)
        let chords = groups.flatMap(\.entries).flatMap(\.alternatives)
        for b in KeyBindings.all { #expect(chords.contains(b.chord.caps(spoken: false)), "\(b.chord.caps(spoken: false))") }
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

    private func panel(client: CGSize) -> ShortcutsPanelModel {
        ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all), width: ShortcutsPanelModel.width(forClient: client.width),
            height: client.height - 2 * Theme.settingsInset, measure: fake)
    }

    override func setUp() { Strings.setLanguage(.en) }
    override func tearDown() { Strings.setLanguage(.it) }

    func testAWideWindowFlowsIntoColumnsAndASmallOneScrolls() {
        // Tall enough for the tallest of the three columns (the model keys made the table longer than a 1080 window).
        let large = panel(client: CGSize(width: 1920, height: 1440))
        let small = panel(client: CGSize(width: 683, height: 384))
        XCTAssertGreaterThan(large.columns, small.columns)
        XCTAssertEqual(large.width, ShortcutsPanelModel.maxW)
        XCTAssertEqual(small.width, 683 - 2 * Theme.settingsInset)
        XCTAssertEqual(large.maxScroll, 0)
        XCTAssertGreaterThan(small.maxScroll, 0)
    }
}
