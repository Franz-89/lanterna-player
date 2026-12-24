import AppKit
import LanternaCore

/// The rows the panels can list, by the name the core gives them.
typealias SettingsRowID = RowId

extension RowId {
    var isRemote: Bool {
        switch self {
        case .remoteQr, .remoteAddress, .remoteCode, .remoteStop: true
        default: false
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

/// A QR code: `size` x `size` modules, row by row, true for a dark one.
struct QRCode: Equatable {
    var size: Int
    var modules: [Bool]

    func isDark(row: Int, column: Int) -> Bool { modules[row * size + column] }
}

struct SettingsRow: Equatable {
    var id: SettingsRowID
    var label: String
    var hint: String?
    var control: SettingsControl
    /// The choices of a segmented row that cannot be picked (shown dimmed, the reason is in the hint).
    var disabled: [Bool] = []
    /// The saved choice when it differs from the one shown (a saved model this Mac cannot run shows as Automatic):
    /// choosing the shown one is then a change too, so the user can replace the saved value.
    var stored: Int?
    /// Text under the label that wraps to the panel's width and replaces the hint (the pairing link, the phones).
    var detail: String?
    /// The picture of the phone remote's QR row.
    var qr: QRCode?

    /// The rows of the phone remote panel draw their information as plain text, not in a box.
    var isNote: Bool {
        if case .info = control { return id.isRemote }
        return false
    }

    /// The height of the picture of the QR row, as on Windows.
    static let qrHeight: CGFloat = 164

    /// The height the value of a note row takes (the picture of the QR row; the wrapped text of the others).
    var noteHeight: CGFloat {
        if id == .remoteQr { return Self.qrHeight }
        guard case .info(let value) = control, !value.isEmpty else { return 0 }
        return TextMeasure.height(value, width: Theme.settingsW - 2 * Theme.settingsPad)
    }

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
        if case .toggle = control {
            return hintText == nil ? Theme.settingsSwitchRowH : max(Theme.settingsSwitchRowH, 29 + hintHeight + 12)
        }
        if isNote { return 24 + noteHeight + hintHeight + 14 }
        return Theme.settingsRowH + hintHeight
    }

    /// The text under the label: the detail when there is one, else the hint.
    var hintText: String? {
        if let detail, !detail.isEmpty { return detail }
        if let hint, !hint.isEmpty { return hint }
        return nil
    }

    /// The width the text under the label wraps to: a switch leaves room for its pill.
    var hintWidth: CGFloat {
        let inner = Theme.settingsW - 2 * Theme.settingsPad
        if case .toggle = control { return inner - 64 }
        return inner
    }

    /// The text under the label is always shown whole: it wraps to `hintWidth` and the row grows (at least one
    /// line; the reasons a choice is unavailable come one under the other as lines of the text).
    var hintHeight: CGFloat {
        guard let text = hintText else { return 0 }
        return max(TextMeasure.height(text, width: hintWidth) + 2, 18)
    }
}

extension SettingsRow {
    /// A row of the core, with the picture of the QR row.
    init(_ row: PanelRow, qr: QRCode? = nil) {
        id = row.id
        label = row.label
        hint = row.hint
        detail = row.detail
        self.qr = qr
        switch row.control {
        case .stepper(let options, let selected): control = .stepper(options: options, selected: Int(selected))
        case .segmented(let options, let selected, let disabled, let stored):
            control = .segmented(options: options, selected: Int(selected))
            self.disabled = disabled
            self.stored = stored.map(Int.init)
        case .toggle(let on): control = .toggle(on: on)
        case .action(let value, let button, let enabled):
            control = .action(value: value, button: button)
            disabled = [!enabled]
        case .info(let value): control = .info(value: value)
        }
    }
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

/// The height wrapped text takes in a panel, in the small panel font.
enum TextMeasure {
    static func height(_ text: String, width: CGFloat) -> CGFloat {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byWordWrapping
        let attributed = NSAttributedString(
            string: text, attributes: [.font: NSFont.systemFont(ofSize: Theme.fontSmall, weight: .regular), .paragraphStyle: style])
        let box = attributed.boundingRect(
            with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin])
        return ceil(box.height)
    }
}
