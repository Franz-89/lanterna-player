import Foundation
import LanternaCore

/// Commands the menu bar sends that the bar does not (the bar uses the ones in `PlayerController`).
extension PlayerController {
    func seekRelative(_ seconds: Double) {
        if let casting { return casting.seekRelative(seconds) }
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
        run("next chapter") { try $0.nextChapter() }
    }
    func previousChapter() {
        guard casting == nil else { return }
        run("previous chapter") { try $0.previousChapter() }
    }
    func selectAudio(_ id: Int64) {
        run("audio track") { try $0.selectAudio(id: id) }
        cast?.tracksChanged()
    }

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
