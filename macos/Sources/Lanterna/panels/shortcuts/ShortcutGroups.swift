import LanternaCore

/// The lines of the shortcuts panel: the core's keyboard table by topic, in display order. Keys that do the same thing
/// share one entry: "Space / K".
enum ShortcutGroups {
    /// In the interface language.
    static func current() -> [ShortcutGroup] {
        Strings.handOverTexts()
        return shortcutGroups()
    }
}
