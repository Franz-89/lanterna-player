import AppKit

/// A line of the shortcuts panel: the key caps of every binding that does the same thing, and what they do.
struct ShortcutEntry: Equatable {
    /// Each alternative is one chord: `["⌘", "O"]`.
    var alternatives: [[String]]
    var description: String
    /// "⌘+O: Open file", for assistive technology.
    var spoken: String
}

struct ShortcutGroup: Equatable {
    var title: String
    var entries: [ShortcutEntry]
}

enum ShortcutGroups {
    /// The table by topic, in display order. Bindings of a topic that do the same thing (same text) share
    /// one entry: "Space / K". Chords that look the same (the menu and `KeyMap` both know the arrows) are listed once.
    static func from(_ bindings: [KeyBinding]) -> [ShortcutGroup] {
        var groups: [ShortcutGroup] = []
        for topic in KeyTopic.allCases {
            var order: [Key] = []
            var shown: [Key: [[String]]] = [:]
            var spoken: [Key: [String]] = [:]
            for b in bindings where b.topic == topic {
                if shown[b.text] == nil { order.append(b.text) }
                let display = b.chord.caps(spoken: false)
                if shown[b.text, default: []].contains(display) { continue }
                shown[b.text, default: []].append(display)
                spoken[b.text, default: []].append(b.chord.caps(spoken: true).joined(separator: "+"))
            }
            guard !order.isEmpty else { continue }
            let entries = order.map { text -> ShortcutEntry in
                let description = Strings.text(text)
                let keys = (spoken[text] ?? []).joined(separator: Strings.text(.shortcutsSpokenOr))
                return ShortcutEntry(
                    alternatives: shown[text] ?? [], description: description,
                    spoken: Strings.format(.shortcutsSpoken, ["keys": keys, "description": description]))
            }
            groups.append(ShortcutGroup(title: topic.title, entries: entries))
        }
        return groups
    }
}
