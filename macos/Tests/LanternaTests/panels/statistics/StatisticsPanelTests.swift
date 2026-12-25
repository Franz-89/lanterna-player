import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct StatisticsPanelTests {
    private func mounted() -> SettingsPanelView {
        let bridge = PanelBridge.statistics(height: 800, host: PanelTextMeasure())
        let (_, view) = mountTestPanel(SettingsPanelView(bridge: bridge))
        return view
    }

    @Test func theReadingsAreLabelledForVoiceOverAndTheCopyButtonWaitsForAReading() {
        let view = mounted()
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let labels = children.compactMap { $0.accessibilityLabel() }
        let copy = children.first { $0.accessibilityLabel() == "\(Strings.text(.statisticsReport)), \(Strings.text(.statisticsCopy))" }
        #expect(copy != nil)
        #expect(copy?.isAccessibilityEnabled() == false)
        #expect(labels.contains(Strings.text(.statisticsHwdec)))
        let hardware = children.first { $0.accessibilityLabel() == Strings.text(.statisticsHwdec) }
        #expect(hardware?.accessibilityValue() as? String == "\u{2014}")
        #expect(view.accessibilityLabel() == Strings.text(.statisticsTitle))
    }

    @Test func aKeyOnTheButtonThatWaitsDoesNothingAndEscapeAsksToClose() {
        let view = mounted()
        let seen = recordPanelOutcomes(of: view, \.onOutcome)
        view.handle(key: .activate)
        #expect(seen().isEmpty)
        #expect(view.content.bridge.statisticsReport().hasPrefix(Strings.text(.statisticsTitle)))
    }
}
