import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct PhoneRemotePanelTests {
    private func rows(clients: [String] = []) -> [SettingsRow] {
        PhoneRemoteRows.make(
            address: "http://192.168.1.5:4000/r/abc/", code: "abc", qr: PhoneQr(size: 33, modules: [Bool](repeating: false, count: 33 * 33)),
            clients: clients)
    }

    private func model(height: CGFloat = 800, clients: [String] = []) -> SettingsPanelModel {
        var model = SettingsPanelModel(rows: rows(clients: clients), height: height)
        model.isRemote = true
        return model
    }

    @Test func theRowsAreTheWindowsOnesInTheWindowsOrder() {
        let rows = self.rows()
        #expect(rows.map(\.id) == [.remoteQr, .remoteAddress, .remoteCode, .remoteStop])
        #expect(rows.map(\.label) == [.remoteScan, .remoteAddress, .remoteCode, .remoteConnectedPhones].map { Strings.text($0) })
        #expect(rows[1].control == .action(value: "", button: Strings.text(.remoteCopy)))
        #expect(rows[3].control == .action(value: "", button: Strings.text(.remoteStop)))
        #expect(rows[3].detail == Strings.text(.remoteNoPhones))
        #expect(self.rows(clients: ["10.0.0.2", "10.0.0.3"])[3].detail == "10.0.0.2\n10.0.0.3")
        #expect(rows.allSatisfy { $0.id.isRemote })
        #expect(SettingsRowID.settingsRows.allSatisfy { !$0.isRemote })
    }

    @Test func theQrRowStaysOnScreenInASmallWindowAndTheOthersWrapTheirText() {
        let panel = model(height: 700)
        let bottom = panel.rowTop(0) + panel.rows[0].height
        #expect(bottom < 400)
        #expect(panel.rows[0].noteHeight == SettingsRow.qrHeight)
        // The long link wraps under its label, so the button sits lower than in a row without text.
        var long = panel.rows[1]
        long.detail = "http://192.168.100.200:55555/r/0123456789abcdef0123456789abcdef/"
        #expect(long.hintHeight > panel.rows[1].hintHeight)
        #expect(long.height > Theme.settingsRowH)
        let more = model(clients: ["10.0.0.2", "10.0.0.3", "10.0.0.4"])
        #expect(more.rows[3].height > panel.rows[3].height)
    }

    @Test func thePanelHasItsTitleNoFootnoteAndTheKeysReachTheButtonsOnly() {
        var panel = model()
        #expect(panel.title == Strings.text(.remoteTitle))
        #expect(!panel.hasFootnote)
        #expect(panel.stops == [.close, .row(1), .row(3)])
        panel.focus = .row(1)
        #expect(!panel.focusVisible)
        #expect(panel.key(.activate) == .changed(SettingsChange(row: .remoteAddress, index: 1)))
        panel.focus = .row(3)
        #expect(panel.key(.activate) == .changed(SettingsChange(row: .remoteStop, index: 1)))
        #expect(panel.click(.close) == .close)
    }

    @Test func thePanelIsNotASetting() {
        var settings = Settings.forTests()
        for id in [SettingsRowID.remoteQr, .remoteAddress, .remoteCode, .remoteStop] {
            #expect(!SettingsRows.apply(SettingsChange(row: id, index: 1), to: &settings))
        }
    }

    @Test func voiceOverNamesTheButtonsByWhatTheyDoAndReadsTheLinkAndThePhones() {
        let (_, view) = mountTestPanel(SettingsPanelView(model: model(clients: ["10.0.0.2"])))
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let labels = children.compactMap { $0.accessibilityLabel() }
        #expect(labels.contains(Strings.text(.remoteCopy)))
        #expect(labels.contains(Strings.text(.remoteStop)))
        #expect(labels.contains(Strings.text(.remoteScan)))
        let copy = children.first { $0.accessibilityLabel() == Strings.text(.remoteCopy) }
        #expect(copy?.accessibilityValue() as? String == "http://192.168.1.5:4000/r/abc/")
        let stop = children.first { $0.accessibilityLabel() == Strings.text(.remoteStop) }
        #expect(stop?.accessibilityValue() as? String == "10.0.0.2")
        let code = children.first { $0.accessibilityLabel() == Strings.text(.remoteCode) }
        #expect(code?.accessibilityValue() as? String == "abc")
        #expect(view.accessibilityLabel() == Strings.text(.remoteTitle))
    }

    @Test func thePagePassesTheWindowsWordsAndColoursAsCss() {
        let page = PhoneRemotePage.make()
        #expect(page.language == Strings.language.code)
        #expect(page.words.map(\.name).first == "title")
        #expect(page.words.count == 26)
        #expect(page.words.first { $0.name == "undo" }?.text == Strings.text(.skipUndo))
        #expect(page.theme.hasPrefix("--background:rgba("))
        #expect(page.theme.contains("--accent:rgba(255,194,99,1);"))
        #expect(page.theme.split(separator: ";").count == 9)
    }
}
