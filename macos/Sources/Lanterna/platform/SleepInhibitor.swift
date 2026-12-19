import Foundation

/// Keeps the Mac awake while something plays. libmpv's render API leaves this to the embedder, so
/// the app holds an activity itself. A playing video keeps the display (screensaver, lock) and the
/// system awake; playing audio keeps only the system awake, so the display may still sleep (same as
/// the Windows app). The decision is a pure function of the playback snapshot so it can be tested
/// without the system.
final class SleepInhibitor {
    enum Hold: Equatable {
        case none
        /// Audio only: the system stays awake, the display may sleep.
        case system
        /// Video: the display and the system stay awake.
        case displayAndSystem
    }

    /// Paused, ended and closed hold nothing; audio-only holds the system; video holds both.
    static func hold(for snapshot: MediaSnapshot) -> Hold {
        guard snapshot.playing else { return .none }
        return snapshot.isAudio ? .system : .displayAndSystem
    }

    static func options(for hold: Hold) -> ProcessInfo.ActivityOptions? {
        switch hold {
        case .none: return nil
        case .system: return [.idleSystemSleepDisabled, .userInitiated]
        case .displayAndSystem: return [.idleDisplaySleepDisabled, .idleSystemSleepDisabled, .userInitiated]
        }
    }

    private var activity: NSObjectProtocol?
    private(set) var current: Hold = .none

    var isHolding: Bool { activity != nil }

    func update(_ snapshot: MediaSnapshot) {
        set(Self.hold(for: snapshot))
    }

    func release() { set(.none) }

    private func set(_ hold: Hold) {
        guard hold != current else { return }
        if let held = activity {
            ProcessInfo.processInfo.endActivity(held)
            activity = nil
        }
        if let options = Self.options(for: hold) {
            activity = ProcessInfo.processInfo.beginActivity(options: options, reason: "Playing media")
        }
        current = hold
    }

    deinit { release() }
}
