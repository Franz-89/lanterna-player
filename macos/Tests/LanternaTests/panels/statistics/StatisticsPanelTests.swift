import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite @MainActor struct StatisticsPanelTests {
    private func reading(source: String = "/v/a.mkv") -> PlaybackStatistics {
        PlaybackStatistics(
            source: source, sourceLabel: SourceName.loggable(source), container: "matroska,webm", videoCodec: "h264", audioCodec: "aac",
            width: 1920, height: 1080, fps: 23.976, hdr: true, transfer: "pq", dolbyVision: true, dolbyVisionProfile: 8,
            videoBitrate: 4_500_000, audioBitrate: 192_000, hardwareDecoder: "videotoolbox", decoderDroppedFrames: 2,
            outputDroppedFrames: 1, avSyncSeconds: -0.0123, audioOutput: "coreaudio / auto / floatp")
    }

    private func values(_ rows: [SettingsRow]) -> [String] {
        rows.compactMap { if case .info(let value) = $0.control { value } else { nil } }
    }

    @Test func theRowsAndTheirOrderAreTheWindowsOnes() {
        let rows = StatisticsRows.make(reading())
        #expect(rows.map(\.id) == [
            .statisticsCopy, .statisticsSource, .statisticsContainer, .statisticsVideoCodec, .statisticsAudioCodec,
            .statisticsResolution, .statisticsFps, .statisticsHdr, .statisticsDolbyVision, .statisticsBitrate,
            .statisticsHwdec, .statisticsDecoderDropped, .statisticsOutputDropped, .statisticsAvSync, .statisticsAudioOutput,
        ])
        #expect(rows.allSatisfy { $0.id.isStatistics })
        #expect(rows.dropFirst().map(\.label) == [
            .statisticsSource, .statisticsContainer, .statisticsVideoCodec, .statisticsAudioCodec, .statisticsResolution,
            .statisticsFps, .statisticsHdr, .statisticsDolbyVision, .statisticsBitrate, .statisticsHwdec, .statisticsDecoderDropped,
            .statisticsOutputDropped, .statisticsAvSync, .statisticsAudioOutput,
        ].map { Strings.text($0) })
    }

    @Test func valuesAreWrittenLikeOnWindows() {
        #expect(values(StatisticsRows.make(reading())) == [
            "/v/a.mkv", "matroska,webm", "h264", "aac", "1920 \u{00d7} 1080", "23.976 fps", "\(Strings.text(.settingYes)) (pq)",
            "\(Strings.text(.settingYes)) (P8)", "4500 kb/s / 192 kb/s", "videotoolbox", "2", "1", "-12.3 ms", "coreaudio / auto / floatp",
        ])
    }

    @Test func missingReadingsAreDashesAndTheCopyButtonWaits() {
        let rows = StatisticsRows.make(nil)
        #expect(values(rows).allSatisfy { $0 == StatisticsRows.missing })
        #expect(rows[0].actionDisabled)
        #expect(!StatisticsRows.make(reading())[0].actionDisabled)
        var partial = reading()
        partial.hdr = nil
        partial.hardwareDecoder = "no"
        partial.audioBitrate = nil
        let shown = values(StatisticsRows.make(partial))
        #expect(shown[6] == StatisticsRows.missing)
        #expect(shown[9] == Strings.text(.statisticsSoftware))
        #expect(shown[8] == "4500 kb/s / \(StatisticsRows.missing)")
    }

    @Test func aMacReadsVideoToolboxAsMpvNamesIt() {
        #expect(StatisticsRows.hardwareDecoderName("videotoolbox") == "videotoolbox")
        #expect(StatisticsRows.hardwareDecoderName("videotoolbox-copy") == "videotoolbox-copy")
        #expect(StatisticsRows.hardwareDecoderName("no") == Strings.text(.statisticsSoftware))
    }

    @Test func theReportListsTheTitleAndEveryReadingButNotTheButton() {
        let report = StatisticsRows.report(StatisticsRows.make(reading()))
        let lines = report.split(separator: "\n").map(String.init)
        #expect(lines.first == Strings.text(.statisticsTitle))
        #expect(lines.count == 15)
        #expect(lines[1] == "\(Strings.text(.statisticsSource)): /v/a.mkv")
        #expect(!report.contains(Strings.text(.statisticsCopy) + ":"))
    }

    @Test func anAddressIsShownAndCopiedWithoutItsCredentialsOrQuery() {
        let address = "https://user:secret@example.test/dir/clip.mp4?token=abc#frag"
        let rows = StatisticsRows.make(reading(source: address))
        let report = StatisticsRows.report(rows)
        for hidden in ["user", "secret", "token", "abc", "frag"] { #expect(!report.contains(hidden), "\(hidden)") }
        #expect(report.contains("https://example.test/dir/clip.mp4"))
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
        #expect(SettingsRowID.settingsRows.allSatisfy { !$0.isStatistics })
        #expect(SettingsRowID.allCases.filter(\.isStatistics).count == 15)
        var settings = Settings.forTests()
        #expect(!SettingsRows.apply(SettingsChange(row: .statisticsCopy, index: 1), to: &settings))
    }
}
