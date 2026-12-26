import AppKit
import LanternaCore

extension SettingsController {
    /// Shows the information of a picture in the panel's place (over the settings, the Statistics or another panel when
    /// one is open). There is nothing to press but the close button, so the keyboard starts there.
    func openImageInfo(facts: [InfoRow]) {
        guard let host else { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let bridge = PanelBridge.imageInfo(facts: facts, height: Double(height), host: panelHost())
        presentPanel(
            .imageInfo, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(bridge: bridge)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(bridge: bridge) })
    }

    /// The facts of the next picture, or the first ones, or the same ones in the new language: the scroll and the
    /// keyboard focus stay.
    func showImageInfo(facts: [InfoRow]) {
        guard imageInfoOpen else { return }
        Strings.handOverTexts()
        panel?.update { $0.setImageInfo(facts: facts) }
    }
}
