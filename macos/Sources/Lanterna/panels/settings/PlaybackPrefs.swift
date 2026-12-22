import CoreGraphics
import Foundation
import LanternaCore

// Pure rules of the common playback options (step 3.P of the Windows app): the delay values and their text,
// the subtitle sizes, the repeat modes, and what the start screen shows for the recent files. No AppKit here.

/// Subtitle and audio delays: millisecond steps, the signed text shown in the menus and the pill.
enum DelayFormat {
    /// Step of the G / H keys.
    static let subtitleStep = 100
    /// Step of the ⇧G / ⇧H keys (headphones and Bluetooth speakers).
    static let audioStep = 50

    static func millis(_ seconds: Double) -> Int { Int((seconds * 1000).rounded()) }

    /// "+300", "−50" (with the real minus sign) or "0".
    static func signed(_ ms: Int) -> String {
        if ms < 0 { return "\u{2212}\(-ms)" }
        return ms == 0 ? "0" : "+\(ms)"
    }

    /// "+300 ms", with the unit of the interface language.
    static func text(_ ms: Int) -> String { Strings.format(.delayMs, ["value": signed(ms)]) }

    /// "Ritardo: +300 ms", the line of the Audio and Subtitles menus.
    static func menuLabel(_ seconds: Double) -> String { Strings.format(.menuDelay, ["value": text(millis(seconds))]) }

    /// "Sottotitoli +300 ms" or "Audio −50 ms".
    static func message(audio: Bool, ms: Int) -> String {
        Strings.format(audio ? .osdAudioDelay : .osdSubtitleDelay, ["value": text(ms)])
    }
}

/// The subtitle sizes of the menu and the settings, in order.
enum SubtitleSizes {
    static let all: [(size: SubtitleSize, key: Key)] = [
        (.small, .subtitleSmall), (.normal, .subtitleNormal), (.large, .subtitleLarge), (.extraLarge, .subtitleExtraLarge),
    ]

    static func label(_ size: SubtitleSize) -> String { Strings.text(all.first { $0.size == size }?.key ?? .subtitleNormal) }
}

/// The repeat modes, in the order the key cycles through them.
enum RepeatModes {
    static let all: [(mode: Repeat, key: Key)] = [(.off, .repeatOff), (.file, .repeatFile), (.folder, .repeatFolder)]

    static func label(_ mode: Repeat) -> String { Strings.text(all.first { $0.mode == mode }?.key ?? .repeatOff) }

    static func next(after mode: Repeat) -> Repeat { repeatNext(mode: mode) }

    static func message(_ mode: Repeat) -> String { Strings.format(.osdRepeat, ["value": label(mode)]) }
}

/// The recent files as the start screen and the menu use them (`windows/src/empty_state/empty.rs`).
enum RecentRules {
    // Vertical layout in points of the start screen with rows: the name, the open button right under it, the
    // heading, then the rows. The distances are the core's, the same on all three apps.
    private static let metrics = startScreenMetrics()
    static let titleH = CGFloat(metrics.titleH)
    static let buttonY = CGFloat(metrics.buttonY)
    static let buttonH = CGFloat(metrics.buttonH)
    static let headingY = CGFloat(metrics.headingY)
    static let headingH = CGFloat(metrics.headingH)
    static let rowsY = CGFloat(metrics.rowsY)
    static let rowPitch = CGFloat(metrics.rowPitch)

    static func name(_ entry: RecentEntry) -> String { SourceName.display(entry.path) }

    /// How much of the file was watched, 0 to 1.
    static func progress(_ entry: RecentEntry) -> CGFloat {
        guard entry.duration > 0, entry.duration.isFinite, entry.position.isFinite else { return 0 }
        return CGFloat(min(max(entry.position / entry.duration, 0), 1))
    }

    /// A file watched to the end has nothing to continue: it stays in the menu only.
    static func isFinished(_ entry: RecentEntry, endMargin: Double = resumeEndMargin()) -> Bool {
        recentIsFinished(entry: entry, endMargin: endMargin)
    }

    /// Where "Continue watching" resumes, `nil` for a file never started or finished.
    static func resumePosition(_ entry: RecentEntry, endMargin: Double = resumeEndMargin()) -> Double? {
        recentContinuePosition(entry: entry, endMargin: endMargin)
    }

    /// The rows of "Continue watching": unfinished files, newest first.
    static func continueEntries(_ entries: [RecentEntry], endMargin: Double = resumeEndMargin()) -> [RecentEntry] {
        recentContinueEntries(entries: entries, endMargin: endMargin)
    }

    /// How many of `entries` rows fit in a window this big; 0 shows the plain start screen.
    static func visibleRows(client: CGSize, entries: Int) -> Int {
        Int(startScreenVisibleRows(clientHeight: Float(client.height), entries: UInt32(entries)))
    }

    /// Size of the start screen for `rows` rows already limited by `visibleRows`.
    static func size(client: CGSize, rows: Int) -> CGSize {
        if rows == 0 { return CGSize(width: Theme.emptyW, height: Theme.emptyH) }
        return CGSize(width: min(Theme.emptyW, max(client.width - 20, 1)), height: CGFloat(startScreenBlockHeight(rows: UInt32(rows))))
    }

    /// The entries of the menu: newest first, files that still exist only, at most `RecentFiles.limit`.
    static func menuFiles(_ entries: [RecentEntry]) -> [RecentEntry] { Array(entries.prefix(RecentFiles.limit)) }
}

/// The rotations the Rotate submenu offers (the core's list), in degrees clockwise on top of the file's own.
enum VideoRotations {
    static let all = menuRotations().map { Int($0) }
}
