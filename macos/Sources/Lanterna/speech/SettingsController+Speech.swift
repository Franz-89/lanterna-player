import AppKit
import LanternaCore

extension SettingsController {
    func rows(for settings: Settings) -> [SettingsRow] {
        SettingsRows.rows(for: settings, speechBytes: speechRows?() ?? 0)
    }

    /// A setting changed, maybe from a key or a menu: the open panel shows the new value where it is, with its
    /// scroll and focus.
    func settingsChanged() {
        guard isOpen, content == .settings, let panel, let settings = player()?.settings else { return }
        panel.setRows(rows(for: settings))
    }

    /// Draws the rows again with the current space (the models were deleted). Only when the settings are what the
    /// shared panel shows: the Statistics or another panel in the slot keeps its own rows.
    func refreshSpeechRows() {
        guard content == .settings, let panel, let settings = player()?.settings else { return }
        panel.refreshLanguage(rows: rows(for: settings))
    }
}
