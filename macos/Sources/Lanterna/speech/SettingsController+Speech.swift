import AppKit
import LanternaCore

extension SettingsController {
    func rows(for settings: Settings) -> [SettingsRow] {
        SettingsRows.rows(for: settings, speechBytes: speechRows?() ?? 0)
    }

    /// Draws the rows again with the current space (the models were deleted).
    func refreshSpeechRows() {
        guard let panel, let settings = player()?.settings else { return }
        panel.refreshLanguage(rows: rows(for: settings))
    }
}
