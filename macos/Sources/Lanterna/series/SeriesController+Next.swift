import AppKit
import LanternaCore

extension SeriesController {
    /// The skip key, or a press on the button: skips the chapter being played, or takes back an automatic skip.
    func skipNow() { call { $0.skipNow(facts: $1) } }

    /// Esc cancels the visible countdown, also with a control focused or in full screen; Return plays at once
    /// when no control has the focus. Returns whether the key was taken.
    func handleKey(_ event: NSEvent) -> Bool {
        let active = !controls.settingsOpen && !controls.menuOpen && !controls.gearOpen && !controls.view.nextPrompt.isHidden
        let key = SeriesRules.nextKey(keyCode: event.keyCode)
        let modified = SeriesRules.isModified(event.modifierFlags)
        switch nextPromptKey(
            key: key, modified: modified, repeat: event.isARepeat, hasFocus: controls.hasKeyboardFocus, promptActive: active)
        {
        case .cancel:
            nextCancel()
            return true
        case .playNow:
            nextPlayNow()
            return true
        case nil:
            return false
        }
    }

    /// The button was pressed, or Return: starts the following episode now, after checking it is still due.
    func nextPlayNow() {
        let following = followingEpisode()
        call { $0.nextPlayNow(following: following, facts: $1) }
    }

    /// Cancel: the file plays to its end and playback stops there.
    func nextCancel() { call { $0.nextCancel(facts: $1) } }

    /// A file reached its end: what the playlist should do.
    func fileEnded() {
        let following = followingEpisode()
        call { $0.fileEnded(following: following, facts: $1) }
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    func tvEnded() -> Bool {
        let goes = session.tvEnded(facts: facts())
        ensureTimer()
        return goes
    }
}
