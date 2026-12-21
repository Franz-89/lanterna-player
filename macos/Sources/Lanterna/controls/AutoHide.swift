import Foundation

/// When the controls hide. The decision is a pure function of the situation, called when something
/// changes and when the one-shot timer fires; nothing polls.
enum AutoHide {
    struct Situation: Equatable {
        var controlsVisible = true
        var hasMedia = false
        var paused = false
        var endOfFile = false
        var settingsOpen = false
        var menuOpen = false
        var pointerOnControls = false
        /// VoiceOver is running: the controls stay, so that its cursor can always reach them (it has no
        /// pointer to wake them with, and they cannot be hidden from it while it looks at them).
        var assistiveTechnology = false
        var dragging = false
        /// Whether the open file lets the controls hide by themselves during playback.
        var autoHide = true
        /// Seconds since the last mouse move, key press or click.
        var idle: TimeInterval = 0
    }

    enum Decision: Equatable {
        /// Controls stay and nothing needs to be scheduled (paused, a menu is open, the pointer rests on them...).
        case stay
        /// Ask again after this many seconds.
        case check(after: TimeInterval)
        case hide
    }

    /// The shortest wait before asking again.
    static let minimumWait: TimeInterval = 0.03

    static func decide(_ s: Situation) -> Decision {
        guard s.controlsVisible, s.hasMedia, !s.paused, !s.endOfFile, !s.settingsOpen, !s.menuOpen, !s.assistiveTechnology, s.autoHide else { return .stay }
        // Busy: the pointer is on the controls or one is being dragged. The caller asks again when that ends.
        if s.pointerOnControls || s.dragging { return .stay }
        if s.idle < Theme.hideAfter { return .check(after: max(Theme.hideAfter - s.idle, minimumWait)) }
        return .hide
    }
}
