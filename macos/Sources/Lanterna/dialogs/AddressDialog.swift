import AppKit

/// The text field of the address sheet. An app with no Edit menu has no ⌘V, ⌘C, ⌘X, ⌘A or ⌘Z for a text field, so
/// the field passes them on itself: Paste works here exactly as in any other field of the system.
final class AddressField: NSTextField {
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard event.type == .keyDown,
              event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.shift) == .command,
              let key = event.charactersIgnoringModifiers?.lowercased()
        else { return super.performKeyEquivalent(with: event) }
        let shift = event.modifierFlags.contains(.shift)
        let action: Selector? = switch key {
        case "v" where !shift: #selector(NSText.paste(_:))
        case "c" where !shift: #selector(NSText.copy(_:))
        case "x" where !shift: #selector(NSText.cut(_:))
        case "a" where !shift: #selector(NSText.selectAll(_:))
        case "z": shift ? Selector(("redo:")) : Selector(("undo:"))
        default: nil
        }
        if let action, NSApp.sendAction(action, to: nil, from: self) { return true }
        return super.performKeyEquivalent(with: event)
    }
}

/// "Address…": a sheet over the player window with one text field. It only collects the text; the app decides
/// whether it is an address it plays (the same rule and the same message as Windows).
enum AddressDialog {
    static let fieldWidth: CGFloat = 360

    /// The alert and its field, not yet shown. The field is the first thing that has the keyboard.
    static func make() -> (alert: NSAlert, field: NSTextField) {
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = Strings.text(.addressPrompt)
        let field = AddressField(frame: NSRect(x: 0, y: 0, width: fieldWidth, height: 24))
        field.placeholderString = "https://"
        field.lineBreakMode = .byTruncatingMiddle
        field.setAccessibilityLabel(Strings.text(.addressPrompt))
        alert.accessoryView = field
        alert.window.appearance = NSAppearance(named: .darkAqua)
        alert.addButton(withTitle: Strings.text(.addressOpen)).keyEquivalent = "\r"
        alert.addButton(withTitle: Strings.text(.setupCancel)).keyEquivalent = "\u{1b}"
        alert.window.initialFirstResponder = field
        return (alert, field)
    }

    /// Shows the sheet over `window`; `done` gets the text typed, or `nil` when the user cancelled. The player keeps
    /// playing behind the sheet.
    static func present(on window: NSWindow, done: @escaping (String?) -> Void) {
        let (alert, field) = make()
        alert.beginSheetModal(for: window) { response in
            done(response == .alertFirstButtonReturn ? field.stringValue : nil)
        }
    }
}
