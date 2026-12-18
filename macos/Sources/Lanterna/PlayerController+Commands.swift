import Foundation
import LanternaCore

/// Commands the menu bar sends that the bar does not (the bar uses the ones in `PlayerController`).
extension PlayerController {
    func seekRelative(_ seconds: Double) {
        if let casting { return casting.seekRelative(seconds) }
        onUserSeek?()
        run("seek") { try $0.seekRelative(secs: seconds) }
    }
    func frameStep(forward: Bool) {
        // A TV has no frames to step through: a minute either way, as the keys do for audio.
        if let casting { return casting.seekRelative(forward ? 60 : -60) }
        run("frame step") { forward ? try $0.frameStep() : try $0.frameBackStep() }
    }
    // Speed and chapters do not exist on the TV.
    func setSpeed(_ speed: Double) {
        guard casting == nil else { return }
        run("speed") { try $0.setSpeed(speed: speed) }
    }
    func nextChapter() {
        guard casting == nil else { return }
        onUserSeek?()
        run("next chapter") { try $0.nextChapter() }
    }
    func previousChapter() {
        guard casting == nil else { return }
        onUserSeek?()
        run("previous chapter") { try $0.previousChapter() }
    }
    func selectAudio(_ id: Int64) {
        run("audio track") { try $0.selectAudio(id: id) }
        cast?.tracksChanged()
    }

    /// Sets the delay of the current file in milliseconds; the core saves it with the file's preferences. Ignored
    /// when another file is playing by the time the command runs.
    func setDelay(audio: Bool, ms: Int, path: String) {
        run("delay") { player in
            guard player.state().path == path else { return }
            if audio { try player.setAudioDelay(seconds: Double(ms) / 1000) } else { try player.setSubtitleDelay(seconds: Double(ms) / 1000) }
        }
    }

    /// Reads the delays remembered for `path`; `done` runs on the main thread (nothing when another file plays).
    func readFilePreferences(path: String, done: @escaping (FilePrefs) -> Void) {
        run("read preferences") { player in
            guard player.state().path == path else { return }
            let prefs = player.filePreferences()
            DispatchQueue.main.async { done(prefs) }
        }
    }

    /// Whether the audio device `name` is in mpv's list; `done` runs on the main thread, and not at all when the list
    /// is empty or cannot be read (a transient answer never counts as "missing").
    func checkAudioDevice(_ name: String, done: @escaping (Bool) -> Void) {
        run("check audio device") { player in
            guard let list = try? player.audioDevices(), !list.isEmpty else { return }
            let present = list.contains { $0.name == name }
            DispatchQueue.main.async { done(present) }
        }
    }

    func setRepeat(_ mode: Repeat) { run("repeat") { try $0.setRepeat(repeat: mode) } }

    /// Opens several files as one playlist, in order.
    func openFiles(_ paths: [String]) throws { try player?.openFiles(paths: paths) }

    /// Moves to a position of the current file (resuming from "Continue watching").
    func seekAbsolute(_ seconds: Double) { run("seek") { try $0.seekAbsolute(secs: seconds) } }

    /// The audio devices mpv lists now (empty when unknown). Read from the player's own mpv, like Windows does.
    func audioDevices() -> [AudioDevice] { (try? player?.audioDevices()) ?? [] }

    /// Puts the output on mpv's default device, or back on `name`, without touching the saved setting.
    func useAudioDevice(_ name: String) { run("audio device") { try $0.setMpvProperty(name: "audio-device", value: name) } }

    /// Loads an external subtitle file; `done` is called on the main thread with the failure, if any.
    func addSubtitleFile(_ path: String, done: @escaping (Error?) -> Void) {
        perform { try $0.addSubtitleFile(path: path) } done: { done($0) }
    }

    /// Saves the current frame to `path` (the folder must exist); `done` runs on the main thread.
    func screenshot(to path: String, done: @escaping (Error?) -> Void) {
        perform { try $0.screenshot(path: path) } done: { done($0) }
    }

    private func perform(_ body: @escaping @Sendable (Player) throws -> Void, done: @escaping @Sendable (Error?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            var failure: Error?
            if let player {
                do { try body(player) } catch { failure = error }
            } else {
                failure = CocoaError(.fileNoSuchFile)
            }
            DispatchQueue.main.async { done(failure) }
        }
    }
}
