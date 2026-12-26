import Foundation
import LanternaCore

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
        /// Something holds the controls: a drag or a press, the open volume slider, keyboard focus.
        var dragging = false
        /// What the kind of the open file allows.
        var profile = defaultMediaProfile()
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

    /// The rule is the core's (`controlsAutoHide`), the same on the three platforms.
    static func decide(_ s: Situation) -> Decision {
        let state = ControlsState(
            visible: s.controlsVisible, hasMedia: s.hasMedia, profile: s.profile, paused: s.paused, ended: s.endOfFile,
            somethingOpen: s.settingsOpen || s.menuOpen, screenReader: s.assistiveTechnology, inUse: s.pointerOnControls || s.dragging,
            idle: s.idle)
        switch controlsAutoHide(state: state, hideAfter: Theme.hideAfter) {
        // In use, or VoiceOver runs: the caller asks again at the next activity.
        case .stay, .inUse: return .stay
        case .after(let seconds): return .check(after: seconds)
        case .hide: return .hide
        }
    }
}
