import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct PhoneRemotePanelTests {
    private func mounted(clients: [String] = []) -> SettingsPanelView {
        let qr = PhoneQr(size: 33, modules: [Bool](repeating: false, count: 33 * 33))
        let bridge = PanelBridge.remote(
            address: "http://192.168.1.5:4000/r/abc/", code: "abc", qr: qr, clients: clients, height: 800, host: PanelTextMeasure())
        return mountTestPanel(SettingsPanelView(bridge: bridge)).1
    }

    @Test func theKeysReachTheButtonsOnlyAndTheLinkIsFirst() {
        let view = mounted(clients: ["10.0.0.2"])
        let seen = recordPanelOutcomes(of: view, \.onOutcome)
        view.handle(key: .activate)
        view.handle(key: .tab(backwards: false))
        view.handle(key: .activate)
        #expect(seen() == [.changed(row: .remoteAddress, index: 1), .changed(row: .remoteStop, index: 1)])
    }

    @Test func voiceOverNamesTheButtonsByWhatTheyDoAndReadsTheLinkAndThePhones() {
        let view = mounted(clients: ["10.0.0.2"])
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
}
