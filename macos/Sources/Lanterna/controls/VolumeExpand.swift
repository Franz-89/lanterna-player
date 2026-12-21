import Foundation

/// When the inline volume slider opens and closes (`decide_volume_expand` in `windows/src/controls/scrub.rs`).
/// It opens as soon as the pointer or keyboard focus is on the speaker button or the slider, and closes
/// `Theme.volumeCollapse` after they leave. Pure, so the tests can walk through the cases.
enum VolumeExpand {
    struct State: Equatable {
        /// The slider is wanted open: the pointer or focus is on it.
        var wanted = false
        /// The pointer left and the collapse timer runs.
        var collapseArmed = false
    }

    enum Step: Equatable {
        case none
        case startExpand
        /// Nothing is open yet: forget a pending expansion.
        case cancelPendingExpand
        case armCollapseTimer
        case collapseNow
    }

    /// `wanted` is whether the pointer/focus is on the slider now; `t` how open it is (0...1).
    static func decide(state: State, wanted: Bool, controlsVisible: Bool, t: CGFloat) -> (State, Step) {
        if wanted {
            return (State(wanted: true, collapseArmed: false), state.wanted ? .none : .startExpand)
        }
        if t <= 0 {
            return (State(), state.wanted || state.collapseArmed ? .cancelPendingExpand : .none)
        }
        if !controlsVisible {
            return (State(), state.wanted || state.collapseArmed ? .collapseNow : .none)
        }
        if state.wanted && !state.collapseArmed {
            return (State(wanted: false, collapseArmed: true), .armCollapseTimer)
        }
        return (State(wanted: false, collapseArmed: state.collapseArmed), .none)
    }

    /// Whether the slider counts as open (it keeps the controls on screen).
    static func isOpen(state: State, t: CGFloat) -> Bool { t > 0 || state.wanted || state.collapseArmed }
}
