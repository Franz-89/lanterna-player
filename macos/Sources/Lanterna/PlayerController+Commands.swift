import Foundation
import LanternaCore

/// Commands the menu bar sends that the bar does not (the bar uses the ones in `PlayerController`).
extension PlayerController {
    func seekRelative(_ seconds: Double) { run("seek") { try $0.seekRelative(secs: seconds) } }
    func frameStep(forward: Bool) {
        run("frame step") { forward ? try $0.frameStep() : try $0.frameBackStep() }
    }
    func setSpeed(_ speed: Double) { run("speed") { try $0.setSpeed(speed: speed) } }
    func nextChapter() { run("next chapter") { try $0.nextChapter() } }
    func previousChapter() { run("previous chapter") { try $0.previousChapter() } }
    func selectAudio(_ id: Int64) { run("audio track") { try $0.selectAudio(id: id) } }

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
