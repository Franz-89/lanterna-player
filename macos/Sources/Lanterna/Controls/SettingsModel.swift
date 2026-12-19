import CoreGraphics
import LanternaCore

// The settings panel without any drawing: which rows it has, what a click or a key does, where every control
// sits, and how a change is written into the settings. Port of `windows/src/ui/settings_panel.rs`; the view
// (`SettingsPanelView`) only paints this model and forwards events to it. Coordinates are panel-local points,
// origin top left.

/// The settings the panel edits, in the order of the rows.
enum SettingsRowID: CaseIterable {
    case uiLanguage, audioLanguage, subtitleLanguage, subtitleMode, rememberPosition, hardwareDecoding, windowSize, seekStep, volumeStep, castQuality
    case subtitleSize, subtitleBackground, rememberRecent, clearerDialogue
    case speechModel, graphicsCard, translationModel, translateAuto, speechSpace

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

// MARK: Value tables and the mapping between settings and rows

enum SettingsRows {
    /// ISO 639-1 codes of the languages offered for the audio and subtitle preferences, in the order of the list.
    static let languageCodes = ["it", "en", "fr", "de", "es", "pt", "ja", "ko", "zh", "ru"]
    /// Those languages with their names in the interface language.
    static var languages: [(code: String, name: String)] {
        languageCodes.map { ($0, Strings.languageName($0) ?? $0.uppercased()) }
    }
    static let seekSteps: [UInt32] = [5, 10]
    static let volumeSteps: [UInt32] = [2, 5, 10]
    static let modes: [SubtitleMode] = [.auto, .always, .off]
    static let windowSizes: [WindowSize] = [.half, .original, .double, .custom]
    static let speechModels: [(model: SpeechModel, key: Key)] = [
        (.auto, .speechModelAuto), (.accurate, .speechModelAccurate), (.fast, .speechModelFast),
    ]
    static let translationModels: [(choice: TranslationChoice, key: Key)] = [
        (.auto, .translationModelAuto), (.light, .translationModelLight), (.accurate, .translationModelAccurate),
    ]

    /// Why a translation model cannot run on this Mac, in words.
    static func reason(_ availability: ModelAvailability) -> String? {
        switch availability {
        case .available: nil
        case .noAppleChip: Strings.text(.macTranslationNeedsAppleChip)
        case .needsMemory(let ramGib): Strings.format(.translationNeedsGpu, ["size": "\(ramGib)"])
        }
    }

    /// What the translation model row says under its label: the sizes of the two models, or what the Mac
    /// cannot run and why.
    static func translationHint(_ hardware: HardwareState) -> String {
        if hardware.light == .available, hardware.accurate == .available {
            return Strings.text(hardware.accurateMaySlowDown ? .translationModelHint8gb : .translationModelHintGpu)
        }
        var lines: [String] = []
        if let why = reason(hardware.light) {
            lines.append(Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelLight), "reason": why]))
        } else {
            lines.append(Strings.text(.translationModelHintLightGpu))
        }
        if let why = reason(hardware.accurate) {
            lines.append(Strings.format(.translationModelHintDisabled, ["model": Strings.text(.translationModelAccurate), "reason": why]))
        }
        return lines.joined(separator: "\n")
    }

    /// The choice a saved one acts as on this Mac: one that cannot run here acts as Automatic.
    static func effectiveTranslationChoice(_ saved: TranslationChoice, _ hardware: HardwareState) -> TranslationChoice {
        switch saved {
        case .light where hardware.light != .available, .accurate where hardware.accurate != .available: .auto
        default: saved
        }
    }

    /// The speech model a saved one acts as: Accurate needs a GPU with 2 GB, else it acts as Automatic.
    static func effectiveSpeechModel(_ saved: SpeechModel, _ hardware: HardwareState) -> SpeechModel {
        saved == .accurate && !hardware.speechAccurateFits ? .auto : saved
    }

    /// The graphics card line: the chip and the memory it shares with the Mac, or why there is none.
    static func graphicsCardValue(_ hardware: HardwareState) -> String {
        guard hardware.hasGpu, !hardware.chip.isEmpty, hardware.memoryGb > 0 else { return Strings.text(.graphicsCardNone) }
        return Strings.format(.graphicsCardValue, ["name": hardware.chip, "size": "\(hardware.memoryGb)"])
    }

    /// The interface language row: "Automatica", then every language in its own name. The selected option is the
    /// language the setting stands for (none, or one that matches nothing, is "Automatica").
    static func interfaceLanguageRow(setting: String?) -> SettingsRow {
        let options = [Strings.settingUiLanguageAuto] + InterfaceLanguage.pickerOrder.map(InterfaceLanguage.nativeName)
        let selected = setting.flatMap(InterfaceLanguage.match).flatMap { InterfaceLanguage.pickerOrder.firstIndex(of: $0) }
        return SettingsRow(
            id: .uiLanguage, label: Strings.settingUiLanguage, hint: nil,
            control: .stepper(options: options, selected: selected.map { $0 + 1 } ?? 0))
    }

    /// Choices of a language row (the languages, then "Nessuna") and the one matching `current` (the first
    /// preferred language). An unknown current language is listed first.
    static func languageOptions(current: String?) -> (options: [String], selected: Int) {
        var options = languages.map(\.name) + [Strings.noLanguage]
        guard let code = current?.lowercased(), !code.isEmpty else { return (options, languages.count) }
        if let index = languages.firstIndex(where: { $0.code == code }) { return (options, index) }
        options.insert(Strings.languageName(code) ?? code.uppercased(), at: 0)
        return (options, 0)
    }

    /// Preferred-language list after choosing option `index` of a row built by `languageOptions` for
    /// `list`: the choice goes first, the other entries stay as fall-backs (at most three in all).
    static func languageChoice(list: [String], index: Int) -> [String] {
        let unknownFirst = list.first.map { first in !languages.contains { $0.code == first } } ?? false
        let offset = unknownFirst ? 1 : 0
        var out: [String] = []
        if index >= offset, index - offset < languages.count {
            out.append(languages[index - offset].code)
        } else if index < offset, let first = list.first {
            out.append(first)
        }
        for language in list where !out.contains(language) && out.count < 3 && index != offset + languages.count {
            out.append(language)
        }
        return out
    }

    /// The rows for the current settings, in the groups of the Windows panel: Playback, Audio, Subtitles, Window.
    static func rows(for s: Settings, hardware: HardwareState = hardwareState(), speechBytes: UInt64 = 0) -> [SettingsRow] {
        let audio = languageOptions(current: s.audioLanguages.first)
        let subs = languageOptions(current: s.subtitleLanguages.first)
        return [
            SettingsRow(
                id: .rememberPosition, label: Strings.settingRemember, hint: Strings.settingRememberHint,
                control: .toggle(on: s.rememberPosition)),
            SettingsRow(
                id: .rememberRecent, label: Strings.text(.rememberRecent), hint: Strings.text(.rememberRecentHint),
                control: .toggle(on: s.rememberRecent)),
            SettingsRow(
                id: .hardwareDecoding, label: Strings.settingHwdec, hint: Strings.settingHwdecHint,
                control: .toggle(on: s.hardwareDecoding)),
            SettingsRow(
                id: .seekStep, label: Strings.settingSeekStep, hint: nil,
                control: .segmented(
                    options: seekSteps.map(Strings.seekStep), selected: seekSteps.firstIndex(of: s.seekStepSecs) ?? 0)),
            SettingsRow(
                id: .castQuality, label: Strings.text(.settingCastQuality), hint: Strings.text(.settingCastQualityHint),
                control: .segmented(
                    options: CastModel.qualities.map(CastModel.qualityName),
                    selected: CastModel.qualities.firstIndex(of: s.castQuality) ?? 0)),
            SettingsRow(
                id: .audioLanguage, label: Strings.settingAudioLanguage, hint: nil,
                control: .stepper(options: audio.options, selected: audio.selected)),
            SettingsRow(
                id: .clearerDialogue, label: Strings.text(.clearerDialogue), hint: nil, control: .toggle(on: s.clearerDialogue)),
            SettingsRow(
                id: .volumeStep, label: Strings.settingVolumeStep, hint: nil,
                control: .segmented(
                    options: volumeSteps.map(Strings.volumeStep), selected: volumeSteps.firstIndex(of: s.volumeStep) ?? 1)),
            SettingsRow(
                id: .subtitleLanguage, label: Strings.settingSubtitleLanguage, hint: nil,
                control: .stepper(options: subs.options, selected: subs.selected)),
            SettingsRow(
                id: .subtitleMode, label: Strings.settingSubtitleMode, hint: nil,
                control: .segmented(
                    options: [Strings.modeAuto, Strings.modeAlways, Strings.modeNever],
                    selected: modes.firstIndex(of: s.subtitleMode) ?? 0)),
            SettingsRow(
                id: .subtitleSize, label: Strings.text(.subtitleSize), hint: nil,
                control: .stepper(
                    options: SubtitleSizes.all.map { Strings.text($0.key) },
                    selected: SubtitleSizes.all.firstIndex { $0.size == s.subtitleScale } ?? 1)),
            SettingsRow(
                id: .subtitleBackground, label: Strings.text(.subtitleBackground), hint: nil, control: .toggle(on: s.subtitleBackground)),
            SettingsRow(
                id: .speechModel, label: Strings.text(.settingSpeechModel),
                hint: hardware.speechAccurateFits ? Strings.text(.settingSpeechModelHint) : Strings.text(.speechAccurateNeedsGpu),
                control: .segmented(
                    options: speechModels.map { Strings.text($0.key) },
                    selected: speechModels.firstIndex { $0.model == effectiveSpeechModel(s.speechModel, hardware) } ?? 0),
                disabled: speechModels.map { $0.model == .accurate && !hardware.speechAccurateFits }),
            SettingsRow(
                id: .graphicsCard, label: Strings.text(.settingGraphicsCard), hint: nil,
                control: .info(value: graphicsCardValue(hardware))),
            SettingsRow(
                id: .translationModel, label: Strings.text(.settingTranslationModel), hint: translationHint(hardware),
                control: .segmented(
                    options: translationModels.map { Strings.text($0.key) },
                    selected: translationModels.firstIndex { $0.choice == effectiveTranslationChoice(s.translationChoice, hardware) } ?? 0),
                disabled: [false, hardware.light != .available, hardware.accurate != .available]),
            SettingsRow(
                id: .translateAuto, label: Strings.text(.settingTranslateAuto), hint: Strings.text(.settingTranslateAutoHint),
                control: .toggle(on: s.translateAuto)),
            SettingsRow(
                id: .speechSpace, label: Strings.text(.settingSpeechSpace), hint: nil,
                control: .action(
                    value: Strings.format(.speechSpaceValue, ["size": "\((speechBytes + 500_000) / 1_000_000)"]),
                    button: Strings.text(.speechSpaceDelete))),
            interfaceLanguageRow(setting: s.uiLanguage),
            SettingsRow(
                id: .windowSize, label: Strings.settingWindowSize, hint: Strings.settingWindowSizeHint,
                control: .stepper(
                    options: [Strings.windowSizeHalf, Strings.windowSizeOriginal, Strings.windowSizeDouble, Strings.windowSizeCustom],
                    selected: windowSizes.firstIndex(of: s.windowSize) ?? 1)),
        ]
    }

    /// Writes a change into the settings. Returns false when nothing changed.
    static func apply(_ change: SettingsChange, to s: inout Settings) -> Bool {
        let before = s
        switch change.row {
        case .uiLanguage:
            let order = InterfaceLanguage.pickerOrder
            s.uiLanguage = change.index >= 1 && change.index <= order.count ? order[change.index - 1].code : nil
        case .audioLanguage: s.audioLanguages = languageChoice(list: s.audioLanguages, index: change.index)
        case .subtitleLanguage: s.subtitleLanguages = languageChoice(list: s.subtitleLanguages, index: change.index)
        case .subtitleMode: s.subtitleMode = modes.indices.contains(change.index) ? modes[change.index] : .auto
        case .rememberPosition: s.rememberPosition = change.index == 1
        case .hardwareDecoding: s.hardwareDecoding = change.index == 1
        case .windowSize: s.windowSize = windowSizes.indices.contains(change.index) ? windowSizes[change.index] : .original
        case .seekStep: s.seekStepSecs = seekSteps.indices.contains(change.index) ? seekSteps[change.index] : 5
        case .volumeStep: s.volumeStep = volumeSteps.indices.contains(change.index) ? volumeSteps[change.index] : 5
        case .castQuality: s.castQuality = CastModel.qualities.indices.contains(change.index) ? CastModel.qualities[change.index] : .auto
        case .subtitleSize:
            s.subtitleScale = SubtitleSizes.all.indices.contains(change.index) ? SubtitleSizes.all[change.index].size : .normal
        case .subtitleBackground: s.subtitleBackground = change.index == 1
        case .rememberRecent: s.rememberRecent = change.index == 1
        case .clearerDialogue: s.clearerDialogue = change.index == 1
        case .speechModel: s.speechModel = speechModels.indices.contains(change.index) ? speechModels[change.index].model : .auto
        case .translateAuto: s.translateAuto = change.index == 1
        case .translationModel:
            s.translationChoice = translationModels.indices.contains(change.index) ? translationModels[change.index].choice : .auto
        // The graphics card is only shown; the button of the space row deletes the models and changes no setting.
        case .graphicsCard, .speechSpace: break
        }
        return s != before
    }
}

// MARK: The panel's state

struct SettingsPanelModel {
    var rows: [SettingsRow]
    /// Scroll offset of the rows in points.
    private(set) var scroll: CGFloat = 0
    /// Height of the panel in points.
    private(set) var height: CGFloat
    var hot: SettingsPart?
    var pressed: SettingsPart?
    var focus: SettingsStop = .row(0)
    /// The focus ring only shows once the keyboard has been used.
    var focusVisible = false

    /// Height of the footnote area under the last row.
    static let footnoteH: CGFloat = 52
    /// Space kept free under the rows.
    static let bottomGap: CGFloat = 8

    init(rows: [SettingsRow], height: CGFloat) {
        self.rows = rows
        self.height = height
    }

    private var innerW: CGFloat { Theme.settingsW - 2 * Theme.settingsPad }

    /// Top of row `i` (unscrolled), below the group title it may carry.
    func rowTop(_ i: Int) -> CGFloat {
        Theme.settingsHeaderH + rows[..<i].reduce(0) { $0 + $1.height + $1.id.headingHeight }
            + (i < rows.count ? rows[i].id.headingHeight : 0)
    }

    /// Total height of the rows and the footnote.
    var contentHeight: CGFloat { rowTop(rows.count) + Self.footnoteH }

    var maxScroll: CGFloat { max(contentHeight - height, 0) }

    /// The height of the area the rows scroll in.
    var viewportHeight: CGFloat { max(height - Theme.settingsHeaderH - Self.bottomGap, 0) }

    mutating func setHeight(_ newHeight: CGFloat) {
        height = newHeight
        scroll = min(max(scroll, 0), maxScroll)
    }

    mutating func scrollBy(_ delta: CGFloat) {
        scroll = min(max(scroll + delta, 0), maxScroll)
    }

    static var closeRect: CGRect {
        CGRect(x: Theme.settingsW - Theme.settingsPad - 36, y: 18, width: 36, height: 36)
    }

    /// Rectangle of the control of row `i` (scrolled).
    func controlRect(_ i: Int) -> CGRect {
        let top = rowTop(i) - scroll
        if case .toggle = rows[i].control {
            return CGRect(x: Theme.settingsPad, y: top, width: innerW, height: Theme.settingsSwitchRowH - 6)
        }
        return CGRect(x: Theme.settingsPad, y: top + 25 + rows[i].hintHeight, width: innerW, height: Theme.settingsControlH)
    }

    var stepperArrowW: CGFloat { Theme.settingsControlH }

    /// The button at the right end of an action row: 38% of the control, at most 150 points.
    static func actionButton(_ r: CGRect) -> CGRect {
        let w = min(r.width * 0.38, 150)
        return CGRect(x: r.maxX - w, y: r.minY, width: w, height: r.height)
    }

    /// Every clickable part with its rectangle, scrolled; the close button is fixed.
    func parts() -> [(part: SettingsPart, rect: CGRect)] {
        var out: [(SettingsPart, CGRect)] = [(.close, Self.closeRect)]
        for (i, row) in rows.enumerated() {
            let r = controlRect(i)
            switch row.control {
            case .toggle:
                out.append((.toggle(i), r))
            case .info:
                break
            case .action:
                out.append((.action(i), Self.actionButton(r)))
            case .stepper:
                out.append((.previous(i), CGRect(x: r.minX, y: r.minY, width: stepperArrowW, height: r.height)))
                out.append((.next(i), CGRect(x: r.minX + stepperArrowW, y: r.minY, width: r.width - stepperArrowW, height: r.height)))
            case .segmented(let options, _):
                let w = r.width / CGFloat(max(options.count, 1))
                for j in options.indices {
                    out.append((.segment(i, j), CGRect(x: r.minX + w * CGFloat(j), y: r.minY, width: w, height: r.height)))
                }
            }
        }
        return out
    }

    /// The part under a panel-local point. Rows scrolled under the header are not clickable there.
    func hit(_ x: CGFloat, _ y: CGFloat) -> SettingsPart? {
        let inRows = y >= Theme.settingsHeaderH && y < height - Self.bottomGap
        let point = CGPoint(x: x, y: y)
        return parts().first { $0.rect.contains(point) && ($0.part == .close || inRows) }?.part
    }

    /// The keyboard goes through the controls; the graphics card line has none.
    var stops: [SettingsStop] {
        [.close] + rows.indices.filter { if case .info = rows[$0].control { false } else { true } }.map { .row($0) }
    }

    private mutating func scrollToFocus() {
        guard case .row(let i) = focus else { return }
        let top = rowTop(i), h = rows[i].height
        if top - scroll < Theme.settingsHeaderH {
            scroll = top - Theme.settingsHeaderH
        } else if top + h - scroll > height - Self.bottomGap {
            scroll = top + h - height + Self.bottomGap
        }
        scroll = min(max(scroll, 0), maxScroll)
    }

    private mutating func moveFocus(_ delta: Int) {
        let all = stops
        let at = all.firstIndex(of: focus) ?? 0
        focus = all[((at + delta) % all.count + all.count) % all.count]
        focusVisible = true
        scrollToFocus()
    }

    /// Selects option `index` of row `i` (clamped); reports a change when the value differs.
    mutating func choose(_ i: Int, _ index: Int) -> SettingsOutcome {
        if case .action = rows[i].control { return .changed(SettingsChange(row: rows[i].id, index: 1)) }
        if case .info = rows[i].control { return .none }
        let clamped = min(max(index, 0), rows[i].optionCount - 1)
        guard clamped != rows[i].selected, !rows[i].isDisabled(clamped) else { return .none }
        switch rows[i].control {
        case .stepper(let options, _): rows[i].control = .stepper(options: options, selected: clamped)
        case .segmented(let options, _): rows[i].control = .segmented(options: options, selected: clamped)
        case .toggle: rows[i].control = .toggle(on: clamped == 1)
        case .action, .info: break
        }
        return .changed(SettingsChange(row: rows[i].id, index: clamped))
    }

    private mutating func step(_ i: Int, _ delta: Int, wrap: Bool) -> SettingsOutcome {
        if case .action = rows[i].control {
            // The arrow keys only move through the rows; the button is pressed with Return or Space.
            return delta > 0 && wrap ? choose(i, 1) : .none
        }
        if case .info = rows[i].control { return .none }
        let n = rows[i].optionCount, at = rows[i].selected
        if rows[i].disabled.contains(true) {
            // A choice that cannot be picked is passed over.
            guard let next = rows[i].enabledOption(from: at, delta: delta, wrap: wrap) else { return .none }
            return choose(i, next)
        }
        let next = wrap ? ((at + delta) % n + n) % n : min(max(at + delta, 0), n - 1)
        return choose(i, next)
    }

    /// Activates a part with the pointer.
    mutating func click(_ part: SettingsPart) -> SettingsOutcome {
        focusVisible = false
        switch part {
        case .close: return .close
        case .segment(let i, let j):
            focus = .row(i)
            return choose(i, j)
        case .previous(let i):
            focus = .row(i)
            return step(i, -1, wrap: true)
        case .next(let i), .toggle(let i), .action(let i):
            focus = .row(i)
            return step(i, 1, wrap: true)
        }
    }

    /// Handles a key.
    mutating func key(_ key: SettingsKey) -> SettingsOutcome {
        switch key {
        case .tab(let backwards):
            moveFocus(backwards ? -1 : 1)
            return .none
        case .up, .down:
            moveFocus(key == .up ? -1 : 1)
            return .none
        case .left, .right:
            focusVisible = true
            guard case .row(let i) = focus else { return .none }
            var wrap = false
            if case .stepper = rows[i].control { wrap = true }
            if case .action = rows[i].control { return .none }
            return step(i, key == .left ? -1 : 1, wrap: wrap)
        case .activate:
            focusVisible = true
            switch focus {
            case .close: return .close
            case .row(let i): return step(i, 1, wrap: true)
            }
        }
    }
}

// MARK: Layout with the video

/// Where the panel sits and how it narrows the space left to the bar, the tooltip and the messages.
enum SettingsLayout {
    /// Width taken from the right of the window while the panel is `progress` (0 to 1) shown.
    static func reserve(progress: CGFloat) -> CGFloat { (Theme.settingsW + Theme.settingsInset) * progress }

    /// Width of the video area left of the panel, in which the bar, tooltip, messages and compass lay out.
    static func contentWidth(client: CGFloat, progress: CGFloat) -> CGFloat {
        max(client - reserve(progress: progress), 0)
    }

    /// Width of the bar. While the panel is open the bar never goes below `Theme.barMinW` (or the width the
    /// window itself would give it).
    static func barWidth(client: CGFloat, progress: CGFloat) -> CGFloat {
        let width = BarLayout.barWidth(clientWidth: contentWidth(client: client, progress: progress))
        guard progress > 0 else { return width }
        return max(width, min(Theme.barMinW, BarLayout.barWidth(clientWidth: client)))
    }

    /// Opacity of the bar while the panel is `progress` shown.
    static func barDim(progress: CGFloat) -> CGFloat { 1 - 0.58 * progress }

    /// Opacity of the empty state while the panel is `progress` shown.
    static func emptyDim(progress: CGFloat) -> CGFloat { 1 - 0.5 * progress }

    /// Where the panel sits when fully shown, top-left origin, in a window `client` large.
    static func panelFrame(client: CGSize, width: CGFloat = Theme.settingsW) -> CGRect {
        let inset = Theme.settingsInset
        return CGRect(
            x: (client.width - width - inset).rounded(), y: inset,
            width: width, height: max(client.height - 2 * inset, 0))
    }

    /// How far right of its place the panel is while `progress` shown (it slides in from the right).
    static func slide(progress: Double) -> CGFloat {
        CGFloat(1 - Motion.settle(progress)) * Theme.settingsSlide
    }
}
