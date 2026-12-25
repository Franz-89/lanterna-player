import AppKit
import LanternaCore

extension SettingsController {
    /// The host the panels of rows ask for the height of their texts, after the core was given the texts of the
    /// interface language.
    func panelHost() -> PanelTextMeasure {
        Strings.handOverTexts()
        return PanelTextMeasure()
    }

    /// Shows the playback statistics in the panel's place (over the settings, the About panel or the playlist when
    /// one is open), with a dash for each reading.
    func openStatistics() {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let bridge = PanelBridge.statistics(height: Double(height), host: panelHost())
        presentPanel(
            .statistics, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(bridge: bridge)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(bridge: bridge) })
    }

    /// A new reading for the open statistics (`nil` while another file loads): the scroll and the keyboard focus stay.
    func showStatistics(_ reading: StatisticsReading?) {
        guard statisticsOpen else { return }
        Strings.handOverTexts()
        panel?.update { $0.setStatistics(reading: reading) }
    }

    /// The text the copy button copies: the title and every reading as shown.
    func statisticsReport() -> String? {
        guard statisticsOpen else { return nil }
        return panel?.content.bridge.statisticsReport()
    }
}
