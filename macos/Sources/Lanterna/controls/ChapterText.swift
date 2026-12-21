import LanternaCore

/// Which chapter a position is in, where a chapter jump goes, and what the seek tooltip and the on-screen
/// message call a chapter (`seek_tooltip_parts` in `windows/src/controls/scrub.rs`, `Osd::Chapter`).
enum ChapterText {
    /// Whether a title says nothing: empty, a timestamp or a numbered label such as "Chapter 01".
    typealias GenericCheck = (String) -> Bool

    /// The chapter containing `secs`, or `nil` before the first one.
    static func index(at secs: Double, starts: [Double]) -> Int? {
        starts.lastIndex { $0 <= secs + 0.001 }
    }

    /// "Chapter N" for a generic title, "Chapter N: Name" otherwise, matching the OSD of a chapter jump.
    static func osdText(index: Int, title: String, isGeneric: GenericCheck = { isGenericChapterTitle(title: $0) }) -> String {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        return Strings.chapter(index: index, title: isGeneric(trimmed) ? "" : trimmed)
    }

    /// The line the seek tooltip shows above the time: the meaningful name as it is, or "Chapter N" for a
    /// generic one; `nil` before the first chapter.
    static func tooltipText(at secs: Double, chapters: [Chapter], isGeneric: GenericCheck = { isGenericChapterTitle(title: $0) }) -> String? {
        guard let i = index(at: secs, starts: chapters.map(\.start)) else { return nil }
        let trimmed = chapters[i].title.trimmingCharacters(in: .whitespacesAndNewlines)
        return isGeneric(trimmed) ? Strings.chapter(index: i, title: "") : trimmed
    }

    /// The chapter a jump goes to, or `nil` when there is none (after the last, or no chapters). Going back
    /// more than 3 s into a chapter restarts it instead of going to the previous one.
    static func jumpTarget(starts: [Double], position: Double, forward: Bool) -> Int? {
        guard !starts.isEmpty else { return nil }
        let current = starts.lastIndex { $0 <= position + 0.05 } ?? 0
        if forward { return current + 1 < starts.count ? current + 1 : nil }
        return position - starts[current] > 3 ? current : max(current - 1, 0)
    }
}
