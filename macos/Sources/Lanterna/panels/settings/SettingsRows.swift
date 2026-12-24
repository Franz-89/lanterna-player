import LanternaCore

/// The rows of the settings and the change a choice makes: the core's, in the interface language.
enum SettingsRows {
    static func rows(for s: Settings, hardware: HardwareState = hardwareState(), speechBytes: UInt64 = 0) -> [SettingsRow] {
        Strings.handOverTexts()
        return settingsRows(settings: s, hardware: hardware, speechBytes: speechBytes).map { SettingsRow($0) }
    }

    /// Writes a change into the settings. Returns false when nothing changed.
    static func apply(_ change: SettingsChange, to s: inout Settings) -> Bool {
        guard let changed = settingsAfterChoice(settings: s, row: change.row, index: UInt32(clamping: change.index)) else { return false }
        s = changed
        return true
    }
}
