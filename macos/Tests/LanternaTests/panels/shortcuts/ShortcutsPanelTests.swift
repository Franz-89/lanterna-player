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
            groups: ShortcutGroups.current(), width: ShortcutsPanelModel.width(forClient: client.width),
            height: client.height - 2 * Theme.settingsInset, measure: fake)
    }

    private func entry(_ groups: [ShortcutGroup], _ description: String) -> ShortcutEntry? {
        groups.flatMap(\.entries).first { $0.description == description }
    }

    // MARK: The table

    /// Every item of the menu bar that has a key in the table shows it, and the window leaves it to the menu or does the
    /// same thing with it.
    @Test func theWindowNeverGivesAMenuKeyAnotherMeaning() throws {
        for item in MenuCommand.allCases {
            guard let command = item.keyCommand else { continue }
            let chord = try #require(menuBarChord(command: command), "\(item) has no key")
            let window = commandForKey(key: chord.key, mods: chord.mods, scope: .timed)
            #expect(window == nil || window == command, "\(item)")
        }
    }

    @Test func everyKeyOfTheKeyboardThatTheTableNamesIsTranslated() {
        #expect(KeyMap.key(keyCode: 49, characters: " ") == .space)
        #expect(KeyMap.key(keyCode: 76, characters: "\u{3}") == .enter)
        #expect(KeyMap.key(keyCode: 122, characters: nil) == .function(number: 1))
        #expect(KeyMap.key(keyCode: 40, characters: "K") == .character(value: "K"))
        #expect(KeyMap.key(keyCode: 40, characters: nil) == nil)
    }

    @Test func menuKeysComeFromTheTableAndBareKeysAreBare() {
        for command in MenuCommand.allCases {
            guard let key = MenuKey.of(command) else { continue }
            #expect(key.modifiers.isEmpty == command.usesBareKey, "\(command)")
        }
        #expect(MenuKey.of(.open) == MenuKey(key: "o", modifiers: .command))
        #expect(MenuKey.of(.fullscreen)?.modifiers == [.command, .control])
        #expect(MenuKey.of(.shortcuts)?.key == String(UnicodeScalar(UInt32(NSF1FunctionKey))!))
    }

    // MARK: Groups

    @Test func theTableBecomesGroupsAndLines() {
        let groups = ShortcutGroups.current()
        #expect(groups.count == 10)
        #expect(groups.first?.title == Strings.text(.menuPlayback))
        let play = entry(groups, Strings.text(.shortcutPlayPause))
        #expect(play?.alternatives == [[Strings.text(.keySpace)], ["K"]])
        // The menu bar and the window both act on the arrows: one chord, listed once.
        #expect(entry(groups, Strings.text(.shortcutSeekBack))?.alternatives == [["←"]])
        #expect(entry(groups, Strings.text(.openFile))?.alternatives == [["⌘", "O"]])
        #expect(entry(groups, Strings.text(.openFile))?.spoken == "⌘+O: \(Strings.text(.openFile))")
        #expect(entry(groups, Strings.text(.shortcutsTitle))?.alternatives == [["F1"]])
        #expect(entry(groups, Strings.text(.accFullscreen))?.alternatives == [["↩"], ["⌃", "⌘", "F"], ["F"]])
        #expect(entry(groups, Strings.text(.shortcutLook))?.alternatives.count == 4)
        #expect(entry(groups, Strings.text(.shortcutFrameBack))?.alternatives == [["⇧", "←"]])
    }

    @Test func spokenNamesUseWordsForArrows() {
        let groups = ShortcutGroups.current()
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
        let groups = ShortcutGroups.current()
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
        let groups = ShortcutGroups.current()
        let focus = groups.first { $0.title == Strings.text(.shortcutsFocus) }
        #expect(focus != nil)
        #expect(focus?.entries.count == 2)
        #expect(groups.last?.title == Strings.text(.shortcutsFocus))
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
            groups: ShortcutGroups.current(), width: ShortcutsPanelModel.width(forClient: client.width),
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
}
