import AppKit
import LanternaCore

/// AppKit key events as the keys of the core's keyboard table (`commandForKey`), which says what each one does.
/// Pure: no AppKit state, so the translation can be tested.
enum KeyMap {
    static let returnKey: UInt16 = 36, keypadEnter: UInt16 = 76, escape: UInt16 = 53
    static let left: UInt16 = 123, right: UInt16 = 124, down: UInt16 = 125, up: UInt16 = 126

    /// The keys known by their place on the keyboard (`kVK_*`); the others are known by what they type.
    private static let byCode: [UInt16: ShortcutKey] = [
        returnKey: .enter, keypadEnter: .enter, escape: .escape, 48: .tab, 49: .space, 51: .backspace,
        left: .left, right: .right, down: .down, up: .up, 115: .home, 116: .pageUp, 119: .end, 121: .pageDown,
        122: .function(number: 1), 109: .function(number: 10), 103: .function(number: 11),
        // The Menu key of a PC keyboard.
        110: .menu,
    ]

    /// `characters` is `charactersIgnoringModifiers`.
    static func key(keyCode: UInt16, characters: String?) -> ShortcutKey? {
        byCode[keyCode] ?? characters.map { .character(value: $0) }
    }

    static func mods(_ flags: NSEvent.ModifierFlags) -> KeyMods {
        KeyMods(
            command: flags.contains(.command), control: flags.contains(.control), option: flags.contains(.option),
            shift: flags.contains(.shift))
    }

    /// The command of a key press for the window; the keys of the menu bar and of the focused bar are not among them.
    static func command(
        keyCode: UInt16, characters: String?, modifiers: NSEvent.ModifierFlags, scope: KeyScope = .timed
    ) -> Command? {
        key(keyCode: keyCode, characters: characters).flatMap { commandForKey(key: $0, mods: mods(modifiers), scope: scope) }
    }
}

extension KeyChord {
    /// The `keyEquivalent` of a menu item; empty for a key no menu item takes.
    var menuKey: String {
        func scalar(_ key: Int) -> String { String(UnicodeScalar(UInt32(key)).map(Character.init) ?? " ") }
        switch key {
        case .character(let value): return value.lowercased()
        case .left: return scalar(NSLeftArrowFunctionKey)
        case .right: return scalar(NSRightArrowFunctionKey)
        case .up: return scalar(NSUpArrowFunctionKey)
        case .down: return scalar(NSDownArrowFunctionKey)
        case .space: return " "
        case .enter: return "\r"
        case .escape: return "\u{1B}"
        case .tab: return "\t"
        case .backspace: return "\u{8}"
        case .pageUp: return scalar(NSPageUpFunctionKey)
        case .pageDown: return scalar(NSPageDownFunctionKey)
        case .home: return scalar(NSHomeFunctionKey)
        case .end: return scalar(NSEndFunctionKey)
        case .function(let number): return scalar(NSF1FunctionKey + Int(number) - 1)
        case .print, .menu: return ""
        }
    }

    /// The `keyEquivalentModifierMask` of a menu item.
    var modifiers: NSEvent.ModifierFlags {
        var flags: NSEvent.ModifierFlags = []
        if mods.command { flags.insert(.command) }
        if mods.control { flags.insert(.control) }
        if mods.option { flags.insert(.option) }
        if mods.shift { flags.insert(.shift) }
        return flags
    }
}

/// The subtitle tracks the C key brings back.
enum SubtitleToggle {
    /// The `(first, second)` tracks to show after the key. Both off when either is showing (or the file has no
    /// subtitle track). Otherwise the first track shown last when the file still has it, else the first track
    /// that is not the second one; the second comes back when it is still there and not the same track.
    static func pick(
        ids: [Int64], currentPrimary: Int64?, currentSecondary: Int64?, lastPrimary: Int64?, lastSecondary: Int64?
    ) -> (primary: Int64?, secondary: Int64?) {
        if currentPrimary != nil || currentSecondary != nil || ids.isEmpty { return (nil, nil) }
        let remembered = lastPrimary.flatMap { ids.contains($0) ? $0 : nil }
        let secondary = lastSecondary.flatMap { ids.contains($0) && $0 != remembered ? $0 : nil }
        let primary = remembered ?? ids.first { $0 != secondary } ?? ids.first
        return (primary, secondary == primary ? nil : secondary)
    }
}

/// Two-finger scrolling: which axis the gesture is on, and how far it has gone.
/// Directions are already corrected for natural scrolling: up and forward (right) are positive.
struct ScrollTracker {
    enum Axis { case vertical, horizontal }

    /// Points of vertical travel per volume step.
    static let pointsPerVolumeStep: CGFloat = 24
    /// Seconds of seek per point: proportional to the length of the file, within limits.
    static func secondsPerPoint(duration: Double) -> Double { min(max(duration / 1200, 0.05), 2) }

    private(set) var axis: Axis?
    private(set) var seekPoints: CGFloat = 0
    private var volumeRemainder: CGFloat = 0

    mutating func reset() {
        axis = nil
        seekPoints = 0
        volumeRemainder = 0
    }

    /// Adds a movement. The first one decides the axis for the whole gesture. Returns the whole volume
    /// steps now due (zero on the horizontal axis, where `seekPoints` grows instead).
    mutating func add(forward: CGFloat, up: CGFloat) -> Int {
        if axis == nil {
            guard forward != 0 || up != 0 else { return 0 }
            axis = abs(forward) > abs(up) ? .horizontal : .vertical
        }
        switch axis {
        case .horizontal:
            seekPoints += forward
            return 0
        default:
            volumeRemainder += up
            let steps = Int((volumeRemainder / Self.pointsPerVolumeStep).rounded(.towardZero))
            volumeRemainder -= CGFloat(steps) * Self.pointsPerVolumeStep
            return steps
        }
    }

    /// Where a seek gesture lands: the start plus the scroll distance, kept inside the file.
    func seekTarget(from start: Double, duration: Double) -> Double {
        min(max(start + Double(seekPoints) * Self.secondsPerPoint(duration: duration), 0), duration)
    }
}

/// Pinch: out enters fullscreen, in leaves it, once per gesture, after a small threshold so that a
/// brush of the trackpad does nothing.
struct PinchTracker {
    enum Result: Equatable { case enterFullscreen, leaveFullscreen }

    static let threshold: CGFloat = 0.25
    private var total: CGFloat = 0
    private var fired = false

    mutating func reset() {
        total = 0
        fired = false
    }

    mutating func add(_ magnification: CGFloat) -> Result? {
        guard !fired else { return nil }
        total += magnification
        if total >= Self.threshold {
            fired = true
            return .enterFullscreen
        }
        if total <= -Self.threshold {
            fired = true
            return .leaveFullscreen
        }
        return nil
    }
}

/// A press on the video that becomes a drag of the window once the pointer has moved far enough.
enum DragRule {
    static let threshold: CGFloat = 4

    static func isDrag(from start: NSPoint, to now: NSPoint) -> Bool {
        hypot(now.x - start.x, now.y - start.y) >= threshold
    }
}

/// What a local event monitor hands back to AppKit. `nil` means "consumed, deliver it to nobody".
/// The obvious `self?.handle(event) ?? event` cannot do that: optional chaining flattens a consumed (`nil`) answer
/// into the same `nil` as a missing owner, so `?? event` gave the key back and a key taken by the open settings panel
/// (Esc) also reached the player shortcuts (Esc left full screen). Only a missing owner passes the event on.
enum MonitorRouting {
    static func result<Owner: AnyObject, Event>(owner: Owner?, event: Event, handle: (Owner, Event) -> Event?) -> Event? {
        guard let owner else { return event }
        return handle(owner, event)
    }
}
