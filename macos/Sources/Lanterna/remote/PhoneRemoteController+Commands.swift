import AppKit
import LanternaCore

extension PhoneRemoteController {
    /// Runs what phones asked, in order, on the main thread. Each goes through the path the keyboard, the bar or the
    /// menu uses for the same thing (`InputController.perform`, `ControlsController.setVolume`, `scrub`, the menu's
    /// actions), so a phone has no powers a person at the window has not.
    ///
    /// The core decides which commands may act now (for the file the phones saw, behind a sheet, for what the file can
    /// do); a command that opens another file ends the batch.
    func run(_ commands: [PhoneCommand]) {
        guard let remote else { return }
        for command in commands {
            guard let load = controls.loadID,
                let allowed = remote.allow(command: command, input: input(), load: Int64(load))
            else { continue }
            if !apply(allowed, load: load) { break }
        }
        refresh()
    }

    /// Whether the commands after this one still belong to the same file.
    private func apply(_ command: PhoneCommand, load: Int) -> Bool {
        let input = controls.window.input
        switch command {
        case .playPause: _ = input?.perform(.togglePause)
        case .seekRelative(let secs): _ = input?.perform(.seekSeconds(secs))
        case .seekTo(let secs):
            let duration = controls.state.duration
            if duration > 0 { controls.scrub(to: min(max(secs / duration, 0), 1), release: true) }
        case .volume(let percent): controls.setVolume(percent / controls.volumeRange)
        case .mute: _ = input?.perform(.toggleMute)
        case .previous:
            controls.stepFile(forward: false, expecting: load)
            return false
        case .next:
            controls.stepFile(forward: true, expecting: load)
            return false
        case .cycleAudio: _ = input?.perform(.cycleAudio)
        case .cycleSubtitle: _ = input?.perform(.cycleSubtitles)
        case .audio(let id): controls.gearSource?.run(.audio(id))
        case .subtitle(let id): controls.gearSource?.run(.subtitle(id))
        case .speed(let value): controls.gearSource?.run(.speed(value))
        case .fullscreen: controls.window.toggleFullScreen(nil)
        case .skip: _ = input?.perform(.skipChapter)
        }
        return true
    }
}
