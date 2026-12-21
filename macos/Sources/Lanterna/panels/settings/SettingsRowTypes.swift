import CoreGraphics
import LanternaCore


/// The settings the panel edits, in the order of the rows.
enum SettingsRowID: CaseIterable {
    case uiLanguage, audioLanguage, subtitleLanguage, subtitleMode, rememberPosition, hardwareDecoding, windowSize, seekStep, volumeStep, castQuality
    case skipIntro, autoNextEpisode
    case subtitleSize, subtitleBackground, rememberRecent, clearerDialogue
    case speechModel, graphicsCard, translationModel, translateAuto, saveSubtitles, speechSpace
    case audioPassthrough
    /// The rows of the Statistics panel, which uses the same panel as the settings: the copy button, then the readings.
    case statisticsCopy, statisticsSource, statisticsContainer, statisticsVideoCodec, statisticsAudioCodec
    case statisticsResolution, statisticsFps, statisticsHdr, statisticsDolbyVision, statisticsBitrate
    case statisticsHwdec, statisticsDecoderDropped, statisticsOutputDropped, statisticsAvSync, statisticsAudioOutput

    /// The rows of the settings, which the Statistics panel does not show.
    static var settingsRows: [SettingsRowID] { allCases.filter { !$0.isStatistics } }

    var isStatistics: Bool {
        switch self {
        case .statisticsCopy, .statisticsSource, .statisticsContainer, .statisticsVideoCodec, .statisticsAudioCodec,
             .statisticsResolution, .statisticsFps, .statisticsHdr, .statisticsDolbyVision, .statisticsBitrate,
             .statisticsHwdec, .statisticsDecoderDropped, .statisticsOutputDropped, .statisticsAvSync, .statisticsAudioOutput:
            true
        default:
            false
        }
    }

    /// The group title drawn above the row, on the first row of each group (Playback, Audio, Subtitles, Window).
    var heading: Key? {
        switch self {
        case .rememberPosition: .menuPlayback
        case .audioLanguage: .menuAudio
        case .subtitleLanguage: .menuSubtitles
        case .uiLanguage: .shortcutsWindow
        default: nil
        }
    }

    /// Space the group title takes above its row.
    var headingHeight: CGFloat { heading == nil ? 0 : 30 }
}

enum SettingsControl: Equatable {
    /// Previous and next arrows around the current value (long lists).
    case stepper(options: [String], selected: Int)
    /// All choices side by side (short lists).
    case segmented(options: [String], selected: Int)
    case toggle(on: Bool)
    /// A value shown as text, with a button that does something (deletes the models).
    case action(value: String, button: String)
    /// A value shown as text, nothing to do with it (the graphics card).
    case info(value: String)
}

struct SettingsRow: Equatable {
    var id: SettingsRowID
    var label: String
    var hint: String?
    var control: SettingsControl
    /// The choices of a segmented row that cannot be picked (shown dimmed, the reason is in the hint).
    var disabled: [Bool] = []

    var optionCount: Int {
        switch control {
        case .stepper(let options, _), .segmented(let options, _): options.count
        case .toggle, .action: 2
        case .info: 0
        }
    }

    var selected: Int {
        switch control {
        case .stepper(_, let selected), .segmented(_, let selected): selected
        case .toggle(let on): on ? 1 : 0
        case .action, .info: 0
        }
    }

    func isDisabled(_ j: Int) -> Bool { disabled.indices.contains(j) && disabled[j] }

    /// The button of an action row cannot be pressed (the copy button while there is nothing to copy).
    var actionDisabled: Bool { isDisabled(0) }

    /// The next choice from `at` in `delta` direction that can be picked, or nil when there is none.
    func enabledOption(from at: Int, delta: Int, wrap: Bool) -> Int? {
        let n = optionCount
        guard n > 0 else { return nil }
        var j = at
        for _ in 0..<n {
            j += delta
            if wrap { j = (j % n + n) % n } else if j < 0 || j >= n { return nil }
            if !isDisabled(j) { return j }
        }
        return nil
    }

    var selectedLabel: String {
        switch control {
        case .stepper(let options, let selected), .segmented(let options, let selected):
            options.indices.contains(selected) ? options[selected] : ""
        case .toggle(let on): on ? Strings.settingOn : Strings.settingOff
        case .action(let value, _), .info(let value): value
        }
    }

    var height: CGFloat {
        if case .toggle = control { return Theme.settingsSwitchRowH }
        return Theme.settingsRowH + hintHeight
    }

    /// A hint under the label of a stepper or segmented row takes a line of its own (one for each line of its
    /// text: the reasons a choice is unavailable come one under the other).
    var hintHeight: CGFloat { hint.map { 18 * CGFloat($0.split(separator: "\n", omittingEmptySubsequences: false).count) } ?? 0 }
}

/// A clickable part of the panel.
enum SettingsPart: Equatable, Hashable {
    case close
    /// Choice `j` of the segmented row `i`.
    case segment(Int, Int)
    case previous(Int)
    case next(Int)
    case toggle(Int)
    /// The button of an action row.
    case action(Int)
}

/// A stop of the keyboard focus.
enum SettingsStop: Equatable {
    case close
    case row(Int)
}

/// A value the user changed: `index` is the selected option (0 or 1 for switches).
struct SettingsChange: Equatable {
    var row: SettingsRowID
    var index: Int
}

enum SettingsOutcome: Equatable {
    case none
    case changed(SettingsChange)
    case close
}

/// Keys the panel reacts to.
enum SettingsKey: Equatable {
    case left, right, up, down
    case tab(backwards: Bool)
    case activate
}
