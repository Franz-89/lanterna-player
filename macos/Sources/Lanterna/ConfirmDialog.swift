import AppKit

/// The two answers a confirmation offers.
enum ConfirmButtons: Equatable {
    case okCancel, yesNo

    /// The default (first) button, the one that agrees, then the other. The words are the ones of the Windows dialog.
    var labels: (agree: String, decline: String) {
        switch self {
        case .okCancel: (Strings.text(.dialogOk), Strings.text(.setupCancel))
        case .yesNo: (Strings.text(.settingYes), Strings.text(.settingNo))
        }
    }
}

/// A question with two buttons, in the dark look of the app: the native alert, forced to the dark appearance so that
/// it never shows as a light box over the dark window. The same texts and buttons as the Windows confirmation window.
enum ConfirmDialog {
    /// The alert for `text`: the application name as title, the text under it, the agreeing button first.
    @MainActor
    static func makeAlert(_ text: String, buttons: ConfirmButtons) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = Strings.appName
        alert.informativeText = text
        alert.window.appearance = NSAppearance(named: .darkAqua)
        let labels = buttons.labels
        alert.addButton(withTitle: labels.agree).keyEquivalent = "\r"
        alert.addButton(withTitle: labels.decline).keyEquivalent = "\u{1b}"
        return alert
    }

    /// Shows the question and returns whether the user agreed (OK or Yes). Blocks until answered.
    @MainActor
    static func ask(_ text: String, buttons: ConfirmButtons) -> Bool {
        makeAlert(text, buttons: buttons).runModal() == .alertFirstButtonReturn
    }
}

#if DEBUG
/// `--debug-ask`: the confirmation dialogs, shown one after the other without the conditions that lead to them.
enum DebugAsk {
    @MainActor
    static func run() {
        let long = "A longer message that has to wrap over several lines, with a path that cannot break "
            + "/Users/someone/Movies/A-very-long-folder-name-without-any-space/and-a-file-name.mkv, and then more text "
            + "to check the height of the window and the placement of the buttons below it."
        for (name, text, buttons) in [
            ("ok-cancel", Strings.text(.castFirewallExplain), ConfirmButtons.okCancel),
            ("yes-no", Strings.text(.castPublicNetwork), .yesNo),
            ("long", long, .okCancel),
        ] {
            print("debug-ask \(name): \(ConfirmDialog.ask(text, buttons: buttons))")
        }
        NSApp.terminate(nil)
    }
}
#endif
