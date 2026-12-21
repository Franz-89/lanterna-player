import AppKit
import LanternaCore

/// The decisions of the series features that do not depend on the window: which end-of-file prompt wins, which
/// keys act on the next-episode button, what the end of a file means, the sleep key's ladder and the answers of
/// the sleep countdown. The rules of the chapters, the countdown and the timer are in the core.
enum SeriesRules {
    /// Credits and preview belong to the end of the video; intro and recap to the start.
    static func isEnd(_ kind: ChapterKind) -> Bool { kind == .credits || kind == .preview }

    /// Whether the next-episode button owns this chapter instead of the skip button. It does for credits and
    /// preview at the end of the video whenever it is shown or autoplay is eligible, including in the lead before
    /// it shows and across several credits chapters.
    static func endSkipYieldsToNext(segment: SkipSegment, duration: Double, nextShown: Bool, autoplayEligible: Bool) -> Bool {
        guard isEnd(segment.kind) else { return false }
        if nextShown { return true }
        return autoplayEligible && duration.isFinite && duration > 0 && segment.start >= duration / 2
    }

    /// The undo of an automatic skip of an end chapter gives way to the next-episode button.
    static func undoYieldsToNext(kind: ChapterKind, nextShown: Bool) -> Bool { isEnd(kind) && nextShown }

    static func skipLabel(_ kind: ChapterKind) -> String {
        switch kind {
        case .intro: Strings.text(.skipIntro)
        case .recap: Strings.text(.skipRecap)
        case .credits: Strings.text(.skipCredits)
        case .preview: Strings.text(.skipPreview)
        }
    }

    static func skippedText(_ kind: ChapterKind) -> String {
        switch kind {
        case .intro: Strings.text(.skippedIntro)
        case .recap: Strings.text(.skippedRecap)
        case .credits: Strings.text(.skippedCredits)
        case .preview: Strings.text(.skippedPreview)
        }
    }

    // MARK: Keys of the next-episode button

    enum PromptKey: Equatable { case cancel, playNow }

    /// Only a fresh, unmodified Esc or Return acts on the next-episode button. Esc cancels even with a control
    /// focused; Return plays only when no control has the focus (⌥↩ and ⇧↩ stay what they are).
    static func nextPromptKey(
        keyCode: UInt16, modifiers: NSEvent.ModifierFlags, isRepeat: Bool, hasFocus: Bool, promptActive: Bool
    ) -> PromptKey? {
        guard promptActive, !isRepeat, modifiers.intersection([.command, .control, .option, .shift]).isEmpty else { return nil }
        switch keyCode {
        case KeyMap.escape: return .cancel
        case KeyMap.returnKey, KeyMap.keypadEnter: return hasFocus ? nil : .playNow
        default: return nil
        }
    }

    // MARK: End of a file

    /// What the end of a file means for the playlist.
    enum FileEnd: Equatable {
        /// The next file was started.
        case advanced
        /// Playback stays at the end: the timer ran out or the next episode was cancelled.
        case stop
        /// Nothing from this feature: the usual rules apply.
        case carryOn
    }

    /// `pip` and `pipEligible`: in picture-in-picture no countdown is shown, so the next episode starts at the real end of
    /// the file when the countdown would have been allowed in the normal window (`pipEligible`: the following episode,
    /// the setting on, no repeat-file, A-B loop or end-of-file timer, not cancelled, a trigger position).
    static func fileEnd(
        sleepStopped: Bool, overlayHeld: Bool, nextFinishedAtEnd: Bool, nextCancelled: Bool, sleepPlaysThrough: Bool, isLast: Bool,
        pip: Bool = false, pipEligible: Bool = false
    ) -> FileEnd {
        if sleepStopped || overlayHeld { return .stop }
        if nextFinishedAtEnd { return .advanced }
        if pip && pipEligible && !nextCancelled { return .advanced }
        if nextCancelled { return .stop }
        if sleepPlaysThrough && !isLast { return .advanced }
        return .carryOn
    }

    // MARK: Sleep timer

    /// The settings the sleep key goes through, in order: off, the minutes, the end of the file, the end of the
    /// playlist, off again.
    static var sleepLadder: [SleepSetting] {
        [.off] + sleepMinutes().map { SleepSetting.minutes(minutes: $0) } + [.endOfFile, .endOfPlaylist]
    }

    static func nextSleepSetting(after current: SleepSetting) -> SleepSetting {
        let ladder = sleepLadder
        let at = ladder.firstIndex(of: current) ?? 0
        return ladder[(at + 1) % ladder.count]
    }

    /// The choice's own words (the menu rows).
    static func sleepChoiceText(_ setting: SleepSetting) -> String {
        switch setting {
        case .off: Strings.text(.sleepOff)
        case .minutes(let minutes): Strings.format(.sleepMinutes, ["minutes": "\(minutes)"])
        case .endOfFile: Strings.text(.sleepEndFile)
        case .endOfPlaylist: Strings.text(.sleepEndPlaylist)
        }
    }

    /// The message of a change and the menu state: for minutes, what is left.
    static func sleepStateText(_ setting: SleepSetting, minutesLeft: UInt32?) -> String {
        switch setting {
        case .off: Strings.text(.osdSleepOff)
        case .minutes(let minutes): Strings.format(.osdSleepMinutes, ["minutes": "\(minutesLeft ?? minutes)"])
        case .endOfFile: Strings.text(.osdSleepEndFile)
        case .endOfPlaylist: Strings.text(.osdSleepEndPlaylist)
        }
    }

    static func sleepActionText(_ action: SleepAction) -> String {
        switch action {
        case .pause: Strings.text(.sleepThenPause)
        case .close: Strings.text(.sleepThenClose)
        case .suspend: Strings.text(.sleepThenSuspend)
        case .shutdown: Strings.text(.sleepThenShutdown)
        }
    }

    /// How the countdown dialog ended.
    enum PowerAnswer: Equatable {
        /// "Do it now".
        case now
        /// Cancel, Esc, or the dialog could not be shown: the Mac stays on.
        case cancelled
        /// The seconds ran out and the app closed the dialog.
        case expired
    }

    /// `chosen` is the button pressed (0 Cancel, 1 Do it now) or `nil` for a dialog closed without one;
    /// `withdrawn` is whether the app closed it at the deadline.
    static func powerAnswer(chosen: Int?, withdrawn: Bool) -> PowerAnswer {
        switch chosen {
        case 1: .now
        case .some: .cancelled
        case nil: withdrawn ? .expired : .cancelled
        }
    }

    /// Whether an answer carries the action out, given whether the deadline passed.
    static func powerGoesAhead(_ answer: PowerAnswer, deadlinePassed: Bool) -> Bool {
        switch answer {
        case .now: true
        case .cancelled: false
        case .expired: deadlinePassed
        }
    }
}
