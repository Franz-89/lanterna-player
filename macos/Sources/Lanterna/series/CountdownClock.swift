import LanternaCore

/// The countdown anchored on a monotonic clock, so the fill can be worked out at draw time: the progress goes
/// from 0 to 1 over the countdown and stops while playback is paused or a panel holds it.
struct CountdownClock: Equatable {
    var remainingMs: UInt64
    /// A monotonic reading (seconds) taken when `remainingMs` was current.
    var capturedAt: Double
    var running: Bool

    static func progress(remainingMs: UInt64, total: UInt64) -> Double {
        guard total > 0 else { return 1 }
        return 1 - Double(min(remainingMs, total)) / Double(total)
    }

    func progress(at now: Double, total: UInt64 = nextEpisodeCountdownMs()) -> Double {
        let elapsed = running ? max(now - capturedAt, 0) * 1000 : 0
        let left = remainingMs > UInt64(elapsed) ? remainingMs - UInt64(elapsed) : 0
        return Self.progress(remainingMs: left, total: total)
    }
}
