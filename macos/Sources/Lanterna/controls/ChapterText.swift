import LanternaCore

/// Which chapter a position is in, where a chapter jump goes, and what the seek tooltip and the on-screen
/// message call a chapter. The decisions are the shared core ones; only the localized text is built here.
enum ChapterText {
    /// Whether a title says nothing: empty, a timestamp or a numbered label such as "Chapter 01".
    typealias GenericCheck = (String) -> Bool

    /// The chapter under a hovered time (seek tooltip), or `nil` before the first one.
    static func index(at secs: Double, starts: [Double]) -> Int? {
        chapterIndexAt(starts: starts, secs: secs).map(Int.init)
    }

    /// The chapter marked as the current one in the menus and the gear panel: the same rule as the Windows and
    /// Linux ones (a hair early counts, the first chapter before it starts); `nil` only without chapters.
    static func playing(at position: Double, starts: [Double]) -> Int? {
        chapterPlayingAt(starts: starts, position: position).map(Int.init)
    }

    /// "Chapter N" for a generic title, "Chapter N: Name" otherwise, matching the OSD of a chapter jump.
    static func osdText(index: Int, title: String, isGeneric: GenericCheck = { chapterShownTitle(title: $0) == nil }) -> String {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        return Strings.chapter(index: index, title: isGeneric(trimmed) ? "" : trimmed)
    }

    /// The line the seek tooltip shows above the time: the meaningful name as it is, or "Chapter N" for a
    /// generic one; `nil` before the first chapter.
    static func tooltipText(at secs: Double, chapters: [Chapter], isGeneric: GenericCheck = { chapterShownTitle(title: $0) == nil }) -> String? {
        guard let i = index(at: secs, starts: chapters.map(\.start)) else { return nil }
        let trimmed = chapters[i].title.trimmingCharacters(in: .whitespacesAndNewlines)
        return isGeneric(trimmed) ? Strings.chapter(index: i, title: "") : trimmed
    }

    /// The chapter a jump goes to, or `nil` when there is none (after the last, or no chapters).
    static func jumpTarget(starts: [Double], position: Double, forward: Bool) -> Int? {
        chapterStepTarget(starts: starts, position: position, forward: forward).map(Int.init)
    }
}
