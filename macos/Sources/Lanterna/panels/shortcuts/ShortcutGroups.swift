import LanternaCore

/// The lines of the shortcuts panel: the core's keyboard table by topic, in display order. Keys that do the same thing
/// share one entry: "Space / K".
enum ShortcutGroups {
    /// In the interface language. `modelOpen` is whether the open file is a 3D model: the panel lists the keys that act on
    /// what is open.
    static func current(modelOpen: Bool = false) -> [ShortcutGroup] {
        Strings.handOverTexts()
        return shortcutGroups(modelOpen: modelOpen)
    }
}
