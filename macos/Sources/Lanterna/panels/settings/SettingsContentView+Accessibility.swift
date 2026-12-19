import AppKit

extension SettingsContentView {
    // MARK: Accessibility

    func refreshAccessibility() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    override func accessibilityChildren() -> [Any]? {
        var out: [PartElement] = []
        for entry in model.parts() {
            let part = entry.part
            var rect = entry.rect
            // The pointer treats the value and the next chevron as one target (a click there steps forward, as on
            // Windows); for accessibility the chevron is its own 40 pt button and the value is plain text.
            if case .next(let i) = part, case .stepper = model.rows[i].control {
                let arrow = model.stepperArrowW
                let value = CGRect(x: rect.minX, y: rect.minY, width: rect.width - arrow, height: rect.height)
                out.append(element(role: .staticText, label: model.rows[i].label, value: model.rows[i].selectedLabel, rect: value, part: nil))
                rect = CGRect(x: rect.maxX - arrow, y: rect.minY, width: arrow, height: rect.height)
            }
            var enabled = true
            if case .segment(let i, let j) = part { enabled = !model.rows[i].isDisabled(j) }
            out.append(element(role: role(of: part), label: label(of: part), value: value(of: part), rect: rect, part: part, enabled: enabled))
        }
        // The graphics card has no control to press: it is text to read.
        for (i, row) in model.rows.enumerated() {
            if case .info(let text) = row.control {
                out.append(element(role: .staticText, label: row.label, value: text, rect: model.controlRect(i), part: nil))
            }
        }
        elements = out
        return out
    }

    private func element(role: NSAccessibility.Role, label: String, value: Any?, rect: CGRect, part: SettingsPart?, enabled: Bool = true) -> PartElement {
        let element = PartElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityFrame(screenFrame(of: rect))
        element.setAccessibilityRole(role)
        element.setAccessibilityLabel(label)
        element.setAccessibilityValue(value)
        element.setAccessibilityEnabled(enabled)
        if let part, enabled {
            element.press = { [weak self] in
                guard let self else { return }
                self.apply(self.model.click(part))
                self.needsDisplay = true
            }
        }
        return element
    }

    /// A rectangle of this (flipped) view in screen coordinates. The accessibility frame in parent space does not
    /// know about flipped views and would put every element mirrored top to bottom.
    func screenFrame(of rect: CGRect) -> CGRect {
        let inWindow = convert(rect, to: nil)
        return window?.convertToScreen(inWindow) ?? inWindow
    }

    private func role(of part: SettingsPart) -> NSAccessibility.Role {
        switch part {
        case .toggle: .checkBox
        case .segment: .radioButton
        default: .button
        }
    }

    private func label(of part: SettingsPart) -> String {
        switch part {
        case .close: Strings.settingsClose
        case .segment(let i, let j):
            if case .segmented(let options, _) = model.rows[i].control { "\(model.rows[i].label), \(options[j])" } else { model.rows[i].label }
        case .previous(let i): "\(model.rows[i].label), \(Strings.previousValue)"
        case .next(let i): "\(model.rows[i].label), \(Strings.nextValue)"
        case .toggle(let i): model.rows[i].label
        case .action(let i):
            if case .action(_, let button) = model.rows[i].control { "\(model.rows[i].label), \(button)" } else { model.rows[i].label }
        }
    }

    private func value(of part: SettingsPart) -> Any? {
        switch part {
        case .segment(let i, let j): model.rows[i].selected == j ? 1 : 0
        case .toggle(let i): model.rows[i].selected
        case .previous(let i), .next(let i), .action(let i): model.rows[i].selectedLabel
        case .close: nil
        }
    }

}
