import LanternaCore

/// The app's settings file in the user's config folder, with the interface language of the system picking the
/// first-run defaults.
enum AppSettingsFile {
    static func load(dirs: Dirs = defaultDirs()) throws -> Settings {
        try loadSettings(dir: dirs.configDir, language: SystemLanguage.current)
    }

    /// Writes on a background queue: a change in the settings panel does not wait for the disk. Only the newest
    /// value is written when several come close together.
    private static let writer = LatestWriter<Settings>(label: "lanterna.settings-file") { settings in
        write(settings, dirs: defaultDirs())
    }

    /// Writes `settings` in the background; a failure is logged, the app keeps running with them in memory.
    static func save(_ settings: Settings) {
        writer.submit(settings)
    }

    /// Returns when every setting saved so far is on disk. Called when the app ends, so the last change is never lost.
    static func flush() {
        writer.flush()
    }

    /// Writes `settings` now, on the calling thread.
    static func write(_ settings: Settings, dirs: Dirs = defaultDirs()) {
        do {
            try saveSettings(settings: settings, dir: dirs.configDir)
        } catch {
            Log.error("cannot save settings: \(error)")
        }
    }
}
