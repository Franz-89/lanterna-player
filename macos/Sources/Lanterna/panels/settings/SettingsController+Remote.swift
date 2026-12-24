import AppKit

extension SettingsController {
    /// Shows the phone remote control in the panel's place (over the settings, the About panel or the playlist when
    /// one is open). The rows are the ones of `PhoneRemoteRows`; the panel opens on the copy button, never on the one
    /// that turns the remote off.
    func openRemote(rows: [SettingsRow]) {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        var model = SettingsPanelModel(rows: rows, height: height)
        model.isRemote = true
        if let copy = rows.firstIndex(where: { $0.id == .remoteAddress }) { model.focus = .row(copy) }
        presentPanel(
            .remote, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(model: model)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(model: model) })
    }

    /// New rows for the open remote panel (a phone connected or left): the scroll and the keyboard focus stay.
    func showRemote(rows: [SettingsRow]) {
        guard remoteOpen else { return }
        panel?.setRows(rows)
    }

    /// The interface language changed: the rows and the title are in the new language.
    func refreshRemoteLanguage(rows: [SettingsRow]) {
        guard remoteOpen else { return }
        panel?.refreshLanguage(rows: rows)
    }
}
