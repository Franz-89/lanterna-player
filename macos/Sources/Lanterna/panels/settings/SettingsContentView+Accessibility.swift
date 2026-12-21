import AppKit

extension SettingsContentView {
    // MARK: Accessibility

    override func accessibilityChildren() -> [Any]? {
        var out: [ActionAccessibilityElement] = []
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
            if case .action(let i) = part { enabled = !model.rows[i].actionDisabled }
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

    private func element(role: NSAccessibility.Role, label: String, value: Any?, rect: CGRect, part: SettingsPart?, enabled: Bool = true) -> ActionAccessibilityElement {
        panelElement(role: role, label: label, rect: rect, value: value, enabled: enabled, press: part.flatMap { part in
            guard enabled else { return nil }
            return { [weak self] in
                guard let self else { return }
                self.apply(self.model.click(part))
                self.needsDisplay = true
            }
        })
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
            // The remote panel's buttons are named by what they do, as on Windows.
            if case .action(_, let button) = model.rows[i].control {
                model.rows[i].id.isRemote ? button : "\(model.rows[i].label), \(button)"
            } else { model.rows[i].label }
        }
    }

    private func value(of part: SettingsPart) -> Any? {
        switch part {
        case .segment(let i, let j): model.rows[i].selected == j ? 1 : 0
        case .toggle(let i): model.rows[i].selected
        case .action(let i): model.rows[i].detail ?? model.rows[i].selectedLabel
        case .previous(let i), .next(let i): model.rows[i].selectedLabel
        case .close: nil
        }
    }

}
