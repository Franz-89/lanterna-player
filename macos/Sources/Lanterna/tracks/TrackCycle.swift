import AppKit

/// Next track when cycling with S or A: subtitles go off → first → … → last → off, audio goes round.
enum TrackCycle {
    /// The id to select next, or `nil` for "off". `ids` must not be empty.
    static func next(ids: [Int64], current: Int64?, allowOff: Bool) -> Int64? {
        guard let first = ids.first else { return nil }
        guard let current, let index = ids.firstIndex(of: current) else { return first }
        if index + 1 < ids.count { return ids[index + 1] }
        return allowOff ? nil : first
    }
}
