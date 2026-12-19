import LanternaCore

/// The app's settings file in the user's config folder, with the interface language of the system picking the
/// first-run defaults.
enum AppSettingsFile {
    static func load(dirs: Dirs = defaultDirs()) throws -> Settings {
        try loadSettings(dir: dirs.configDir, language: SystemLanguage.current)
    }

    /// Writes `settings`; a failure is logged, the app keeps running with them in memory.
    static func save(_ settings: Settings, dirs: Dirs = defaultDirs()) {
        do {
            try saveSettings(settings: settings, dir: dirs.configDir)
        } catch {
            Log.error("cannot save settings: \(error)")
        }
    }
}
