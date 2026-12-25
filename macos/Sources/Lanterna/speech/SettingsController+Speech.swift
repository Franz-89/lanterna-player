import AppKit
import LanternaCore

extension SettingsController {
    /// The panel of rows that shows the settings on this Mac, `height` points tall.
    func settingsBridge(for settings: Settings, height: CGFloat) -> PanelBridge {
        PanelBridge.settings(
            settings: settings, hardware: hardwareState(), speechBytes: speechRows?() ?? 0, height: Double(height), host: panelHost())
    }

    /// A setting changed, maybe from a key or a menu: the open panel shows the new value where it is, with its
    /// scroll and focus.
    func settingsChanged() {
        guard isOpen, content == .settings else { return }
        refreshSpeechRows()
    }

    /// Draws the rows again with the current space (the models were deleted) or in the new language. Only when the
    /// settings are what the shared panel shows: the Statistics or another panel in the slot keeps its own rows.
    func refreshSpeechRows() {
        guard content == .settings, let panel, let settings = player()?.settings else { return }
        Strings.handOverTexts()
        panel.update { $0.setSettings(settings: settings, hardware: hardwareState(), speechBytes: speechRows?() ?? 0) }
    }
}
