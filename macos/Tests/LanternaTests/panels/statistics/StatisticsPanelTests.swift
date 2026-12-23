import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct StatisticsPanelTests {
    /// A reading as the core gives it: the copy button and a few of the facts.
    private func reading(source: String = "/v/a.mkv") -> StatisticsReading {
        func fact(_ id: RowId, _ label: Key, _ value: String) -> PanelRow {
            PanelRow(id: id, label: Strings.text(label), hint: nil, detail: nil, control: .info(value: value))
        }
        var rows = [
            PanelRow(
                id: .statisticsCopy, label: Strings.text(.statisticsReport), hint: nil, detail: nil,
                control: .action(value: "", button: Strings.text(.statisticsCopy), enabled: true)),
            fact(.statisticsSource, .statisticsSource, "/v/a.mkv"),
            fact(.statisticsHwdec, .statisticsHwdec, "videotoolbox"),
        ]
        while rows.count < 15 { rows.append(fact(.statisticsFps, .statisticsFps, "23.976 fps")) }
        return StatisticsReading(source: source, rows: rows)
    }

    @Test func missingReadingsAreDashesAndTheCopyButtonWaits() {
        let rows = StatisticsRows.make(nil)
        #expect(rows.count == 15)
        #expect(rows.dropFirst().allSatisfy { $0.control == .info(value: "\u{2014}") })
        #expect(rows[0].actionDisabled)
        #expect(!StatisticsRows.make(reading())[0].actionDisabled)
    }

    @Test func theReportListsTheTitleAndEveryReadingButNotTheButton() {
        let report = StatisticsRows.report(StatisticsRows.make(reading()))
        let lines = report.split(separator: "\n").map(String.init)
        #expect(lines.first == Strings.text(.statisticsTitle))
        #expect(lines.count == 15)
        #expect(lines[1] == "\(Strings.text(.statisticsSource)): /v/a.mkv")
        #expect(!report.contains(Strings.text(.statisticsCopy) + ":"))
    }

    // MARK: The panel

    private func model(rows: [SettingsRow], height: CGFloat) -> SettingsPanelModel {
        var model = SettingsPanelModel(rows: rows, height: height)
        model.isStatistics = true
        return model
    }

    @Test func theStatisticsPanelHasItsTitleNoFootnoteAndScrollsInASmallWindow() {
        let rows = StatisticsRows.make(reading())
        let tall = model(rows: rows, height: 1400)
        #expect(tall.title == Strings.text(.statisticsTitle))
        #expect(tall.maxScroll == 0)
        var small = model(rows: rows, height: 300)
        #expect(small.maxScroll > 0)
        #expect(small.contentHeight == small.rowTop(rows.count) + SettingsPanelModel.statisticsBottomH)
        small.scrollBy(10_000)
        #expect(small.scroll == small.maxScroll)
        // New readings keep the place in the list.
        small.setRows(StatisticsRows.make(nil))
        #expect(small.scroll == small.maxScroll)
        let settings = SettingsPanelModel(rows: rows, height: 300)
        #expect(settings.title == Strings.settingsTitle)
        #expect(settings.contentHeight == settings.rowTop(rows.count) + SettingsPanelModel.footnoteH)
    }

    @Test func theKeyboardReachesTheCopyButtonAndTheCloseButtonOnly() {
        var panel = model(rows: StatisticsRows.make(reading()), height: 700)
        #expect(panel.stops == [.close, .row(0)])
        #expect(panel.key(.activate) == .changed(SettingsChange(row: .statisticsCopy, index: 1)))
        // Nothing to copy yet: the button does nothing, by key or by click.
        var waiting = model(rows: StatisticsRows.make(nil), height: 700)
        #expect(waiting.key(.activate) == .none)
        #expect(waiting.click(.action(0)) == .none)
        #expect(panel.click(.close) == .close)
    }

    @Test func theReadingsAreLabelledForVoiceOver() {
        let content = SettingsContentView(model: model(rows: StatisticsRows.make(reading()), height: 800))
        let (_, view) = mountTestPanel(SettingsPanelView(model: content.model))
        let children = view.content.accessibilityChildren() as? [NSAccessibilityElement] ?? []
        let labels = children.compactMap { $0.accessibilityLabel() }
        #expect(labels.contains("\(Strings.text(.statisticsReport)), \(Strings.text(.statisticsCopy))"))
        #expect(labels.contains(Strings.text(.statisticsHwdec)))
        let hardware = children.first { $0.accessibilityLabel() == Strings.text(.statisticsHwdec) }
        #expect(hardware?.accessibilityValue() as? String == "videotoolbox")
        #expect(view.accessibilityLabel() == Strings.text(.statisticsTitle))
    }

    @Test func theStatisticsAreNotASetting() {
        var settings = Settings.forTests()
        #expect(!SettingsRows.apply(SettingsChange(row: .statisticsCopy, index: 1), to: &settings))
    }
}
