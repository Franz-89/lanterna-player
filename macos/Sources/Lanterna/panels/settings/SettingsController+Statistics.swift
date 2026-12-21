import AppKit
import LanternaCore

extension SettingsController {
    /// Shows the playback statistics in the panel's place (over the settings, the About panel or the playlist when
    /// one is open). The rows are the ones of `StatisticsRows`.
    func openStatistics(rows: [SettingsRow]) {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        var model = SettingsPanelModel(rows: rows, height: height)
        model.isStatistics = true
        presentPanel(
            .statistics, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(model: model)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(model: model) })
    }

    /// New readings for the open statistics: the scroll and the keyboard focus stay.
    func showStatistics(rows: [SettingsRow]) {
        guard statisticsOpen else { return }
        panel?.setRows(rows)
    }
}
