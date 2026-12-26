import AppKit
import LanternaCore

extension SettingsController {
    /// Shows the phone remote control in the panel's place (over the settings, the About panel or the playlist when
    /// one is open). The panel opens on the copy button, never on the one that turns the remote off.
    func openRemote(session: PhoneSession, clients: [String]) {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let bridge = PanelBridge.remote(
            address: session.address, code: session.code, qr: session.qr, clients: clients, height: Double(height), host: panelHost())
        presentPanel(
            .remote, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(bridge: bridge)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(bridge: bridge) })
    }

    /// New phones for the open remote panel, or its texts in the new language: the scroll and the keyboard focus stay.
    func showRemote(session: PhoneSession, clients: [String]) {
        guard remoteOpen else { return }
        Strings.handOverTexts()
        panel?.update { $0.setRemote(address: session.address, code: session.code, qr: session.qr, clients: clients) }
    }
}
