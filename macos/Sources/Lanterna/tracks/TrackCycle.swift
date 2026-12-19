import AppKit
import LanternaCore

/// Next track when cycling with S or A: subtitles go off → first → … → last → off, audio goes round.
enum TrackCycle {
    /// The id to select next, or `nil` for "off". `ids` must not be empty.
    static func next(ids: [Int64], current: Int64?, allowOff: Bool) -> Int64? {
        nextTrackId(ids: ids, current: current, allowOff: allowOff)
    }
}
