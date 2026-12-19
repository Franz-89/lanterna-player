import AppKit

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
