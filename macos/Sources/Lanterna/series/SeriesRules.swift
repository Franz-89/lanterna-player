import AppKit
import LanternaCore

/// The words of the series features: the skip buttons, the sleep timer's choices and messages. Every rule (which
/// prompt wins, which keys act, what the end of a file means, the sleep ladder, the power answers) is in the core.
enum SeriesRules {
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

    /// The key a press is, for the core's rule of which keys act on the button.
    static func nextKey(keyCode: UInt16) -> NextKey? {
        switch keyCode {
        case KeyMap.escape: .escape
        case KeyMap.returnKey, KeyMap.keypadEnter: .enter
        default: nil
        }
    }

    /// Whether Command, Control, Option or Shift is held.
    static func isModified(_ modifiers: NSEvent.ModifierFlags) -> Bool {
        !modifiers.intersection([.command, .control, .option, .shift]).isEmpty
    }

    // MARK: Sleep timer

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
        case .minutes: Strings.format(.osdSleepMinutes, ["minutes": "\(sleepLabelMinutes(setting: setting, minutesLeft: minutesLeft) ?? 0)"])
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
}
