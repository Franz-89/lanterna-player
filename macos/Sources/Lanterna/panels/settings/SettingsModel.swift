import CoreGraphics
import LanternaCore

// The settings panel without any drawing: which rows it has, what a click or a key does, where every control
// sits, and how a change is written into the settings. Port of `windows/src/panels/settings/settings_panel.rs`; the view
// (`SettingsPanelView`) only paints this model and forwards events to it. Coordinates are panel-local points,
// origin top left.

// MARK: Value tables and the mapping between settings and rows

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
    /// The panel shows the playback statistics: another title and no footnote.
    var isStatistics = false
    /// The panel shows the phone remote control: its own title and no footnote.
    var isRemote = false
    /// The panel shows the information of the open picture: its own title and no footnote.
    var isImageInfo = false
    /// The title at the top of the panel.
    var title: String {
        if isRemote { return Strings.text(.remoteTitle) }
        if isImageInfo { return Strings.text(.imageInfo) }
        return isStatistics ? Strings.text(.statisticsTitle) : Strings.settingsTitle
    }

    /// Height of the footnote area under the last row.
    static let footnoteH: CGFloat = 52
    /// Space under the last row of the statistics, which have no footnote.
    static let statisticsBottomH: CGFloat = 12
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
    var contentHeight: CGFloat { rowTop(rows.count) + (hasFootnote ? Self.footnoteH : Self.statisticsBottomH) }

    /// Only the settings end with a footnote.
    var hasFootnote: Bool { !isStatistics && !isRemote && !isImageInfo }

    var maxScroll: CGFloat { max(contentHeight - height, 0) }

    /// The height of the area the rows scroll in.
    var viewportHeight: CGFloat { max(height - Theme.settingsHeaderH - Self.bottomGap, 0) }

    /// Shows new values in the same rows: the scroll and the keyboard focus stay where they are.
    mutating func setRows(_ new: [SettingsRow]) {
        rows = new
        if case .row(let i) = focus, i >= new.count { focus = .close }
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
    }

    mutating func setHeight(_ newHeight: CGFloat) {
        height = newHeight
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
    }

    mutating func scrollBy(_ delta: CGFloat) {
        scroll = PanelScroll.clamped(scroll + delta, maximum: maxScroll)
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
        // The value of a note row sits right under its label.
        if rows[i].isNote { return CGRect(x: Theme.settingsPad, y: top + 22, width: innerW, height: rows[i].noteHeight) }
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
        scroll = PanelScroll.clamped(scroll, maximum: maxScroll)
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
        if case .action = rows[i].control {
            return rows[i].actionDisabled ? .none : .changed(SettingsChange(row: rows[i].id, index: 1))
        }
        if case .info = rows[i].control { return .none }
        let clamped = min(max(index, 0), rows[i].optionCount - 1)
        let savedDiffers = rows[i].stored.map { $0 != clamped } ?? false
        guard clamped != rows[i].selected || savedDiffers, !rows[i].isDisabled(clamped) else { return .none }
        rows[i].stored = nil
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
