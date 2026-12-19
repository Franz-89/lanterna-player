import Foundation

/// Keeps the display (and so the screensaver and the lock) from starting while a video plays.
/// libmpv's render API leaves this to the embedder, so the app holds an activity itself.
/// The decision is a pure function of the playback snapshot so it can be tested without the system.
final class SleepInhibitor {
    /// A video that is playing keeps the display awake. Paused, ended, closed and audio-only do not.
    static func wantsDisplayAwake(_ snapshot: MediaSnapshot) -> Bool {
        snapshot.playing && !snapshot.isAudio
    }

    private var activity: NSObjectProtocol?

    var isHolding: Bool { activity != nil }

    func update(_ snapshot: MediaSnapshot) {
        set(held: Self.wantsDisplayAwake(snapshot))
    }

    func release() { set(held: false) }

    private func set(held: Bool) {
        if held, activity == nil {
            activity = ProcessInfo.processInfo.beginActivity(
                options: [.idleDisplaySleepDisabled, .userInitiated], reason: "Playing a video")
        } else if !held, let current = activity {
            ProcessInfo.processInfo.endActivity(current)
            activity = nil
        }
    }

    deinit { release() }
}
