import AppKit
import LanternaCore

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

extension KeyScope {
    /// Whether a shortcut of this scope is listed in the panel (the rule of `KeyScope::listed` in the core): while a 3D
    /// model is open the `Any` and `Model` ones, otherwise every one but the `Model` ones.
    func listed(modelOpen: Bool) -> Bool { self == .any || (self == .model) == modelOpen }
}

enum ShortcutGroups {
    /// The shortcuts that can act on what is open: `listed` by scope, and while a model is open also without the keys
    /// and commands a model ignores.
    static func isListed(_ b: KeyBinding, modelOpen: Bool) -> Bool {
        b.scope.listed(modelOpen: modelOpen) && !(modelOpen && modelIgnores(b))
    }

    /// Whether a model does nothing for this binding: the keys the profile of a model refuses (pause, seeks, frame
    /// steps, volume, speed, subtitles, A-B, fill) and the menu commands that need a video (repeat, screenshot,
    /// statistics). Picture-in-Picture and the picture and 360 keys are of another scope and never reach here.
    static func modelIgnores(_ b: KeyBinding) -> Bool {
        switch b.handler {
        case .keyMap(let action):
            return !InputController.profileAllows(action, mediaProfile(kind: .model, duration: 0, image: nil))
        case .menu(let command):
            return command == .cycleRepeat || command == .screenshot || command == .statistics
        case .barFocus, .system:
            return false
        }
    }

    /// The heading a binding is listed under: the look keys (⌥ + arrows) turn a model, so with one open they sit with
    /// its keys, not with the 360 video.
    private static func topic(of b: KeyBinding, modelOpen: Bool) -> KeyTopic {
        if modelOpen, case .keyMap(.look) = b.handler { return .models }
        return b.topic
    }

    /// The table by topic, in display order. Bindings of a topic that do the same thing (same text) share
    /// one entry: "Space / K". Chords that look the same (the menu and `KeyMap` both know the arrows) are listed once.
    /// `modelOpen` is whether the open file is a 3D model.
    static func from(_ bindings: [KeyBinding], modelOpen: Bool = false) -> [ShortcutGroup] {
        var groups: [ShortcutGroup] = []
        for topic in KeyTopic.allCases {
            var order: [Key] = []
            var shown: [Key: [[String]]] = [:]
            var spoken: [Key: [String]] = [:]
            for b in bindings where isListed(b, modelOpen: modelOpen) && Self.topic(of: b, modelOpen: modelOpen) == topic {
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
