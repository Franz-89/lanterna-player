import AppKit
import LanternaCore

extension PhoneRemoteController {
    /// Runs what phones asked, in order, on the main thread. Each goes through the path the keyboard, the bar or the
    /// menu uses for the same thing (`InputController.perform`, `ControlsController.setVolume`, `scrub`, the menu's
    /// actions), so a phone has no powers a person at the window has not.
    ///
    /// Commands were decided for the file the phone showed. When another file is open by the time one runs, it and
    /// the rest of the batch are dropped; so are the ones after a command that opens another file.
    func run(_ commands: [PhoneCommand]) {
        guard let load = controls.loadID, controls.hasMedia else { return }
        for command in commands {
            guard controls.loadID == load else { break }
            if !apply(command, load: load) { break }
        }
        refresh()
    }

    /// Whether the commands after this one still belong to the same file.
    private func apply(_ command: PhoneCommand, load: Int) -> Bool {
        let input = controls.window.input
        // A question is waiting on the window (sleep, address, Insta360, consent): the phone may only do what the
        // sheet leaves a viewer to do, not change the file, the tracks, the speed, the window or skip.
        if controls.window.attachedSheet != nil {
            switch command {
            case .playPause, .seekRelative, .seekTo, .volume, .mute: break
            default: return true
            }
        }
        switch command {
        case .playPause: _ = input?.perform(.togglePause)
        case .seekRelative(let secs): _ = input?.perform(.seekSeconds(secs))
        case .seekTo(let secs):
            let duration = controls.state.duration
            if controls.profile.timeline, duration > 0 { controls.scrub(to: min(max(secs / duration, 0), 1), release: true) }
        case .volume(let percent):
            if controls.profile.volume { controls.setVolume(min(max(percent / controls.volumeRange, 0), 1)) }
        case .mute: _ = input?.perform(.toggleMute)
        case .previous:
            controls.stepFile(forward: false, expecting: load)
            return false
        case .next:
            controls.stepFile(forward: true, expecting: load)
            return false
        case .cycleAudio: _ = input?.perform(.cycleAudio)
        case .cycleSubtitle: _ = input?.perform(.cycleSubtitles)
        case .audio(let id):
            if hasTrack(id, .audio) { controls.gearSource?.run(.audio(id)) }
        case .subtitle(let id):
            if id.map({ hasTrack($0, .subtitle) }) ?? true { controls.gearSource?.run(.subtitle(id)) }
        case .speed(let value):
            if !controls.cast.isActive, controls.profile.speed { controls.gearSource?.run(.speed(value)) }
        case .fullscreen:
            if controls.profile.fullScreen { controls.window.toggleFullScreen(nil) }
        case .skip:
            if controls.series.skipShown != .hidden { _ = input?.perform(.skipChapter) }
        }
        return true
    }

    private func hasTrack(_ id: Int64, _ kind: TrackKind) -> Bool {
        controls.info?.tracks.contains { $0.id == id && $0.kind == kind } ?? false
    }
}
