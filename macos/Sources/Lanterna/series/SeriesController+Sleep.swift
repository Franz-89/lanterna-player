import AppKit
import LanternaCore

extension SeriesController {
    /// What the menus and the gear panel show of the timer.
    var sleepMenuState: SleepMenuState {
        SleepMenuState(
            setting: session.sleepSetting(), minutesLeft: session.sleepMinutesLeft(nowMs: hooks.now()), action: sleepAction)
    }

    func setSleepTimer(_ setting: SleepSetting) { call { $0.setSleep(setting: setting, facts: $1) } }

    /// The T key: off, the minutes, the end of the file, the end of the playlist, off again.
    func cycleSleepTimer() { call { $0.cycleSleep(facts: $1) } }

    func setSleepAction(_ action: SleepAction) {
        guard var settings = hooks.settings(), settings.sleepAction != action else { return }
        settings.sleepAction = action
        hooks.saveSettings(settings)
    }
}

/// The countdown dialog as a sheet of the player window: "Cancel" is the first button and answers Esc, "Do it
/// now" the second (no key reaches it).
final class SheetCountdown: CountdownDialog {
    let alert = NSAlert()
    private weak var window: NSWindow?

    init(window: NSWindow?, text: String, answer: @escaping (Int?) -> Void) {
        self.window = window
        alert.messageText = text
        alert.alertStyle = .warning
        alert.addButton(withTitle: Strings.text(.setupCancel))
        alert.addButton(withTitle: Strings.text(.sleepNow))
        // Esc cancels in every language: NSAlert only finds its Esc button by the English title "Cancel".
        // Return then does nothing and Space presses the focused Cancel: no key reaches "Do it now".
        alert.buttons[0].keyEquivalent = "\u{1b}"
        let finish: (NSApplication.ModalResponse) -> Void = { response in
            switch response {
            case .alertFirstButtonReturn: answer(0)
            case .alertSecondButtonReturn: answer(1)
            default: answer(nil)
            }
        }
        // A minimised window or a hidden app still has a window: it comes back so that the question can be answered.
        let hidden = NSApplication.shared.isHidden
        if let window, window.isVisible || window.isMiniaturized || hidden {
            if hidden { NSApplication.shared.unhide(nil) }
            if window.isMiniaturized { window.deminiaturize(nil) }
            alert.beginSheetModal(for: window, completionHandler: finish)
        } else {
            // No window to hang the sheet on: the Mac is left alone.
            DispatchQueue.main.async { finish(.alertFirstButtonReturn) }
        }
    }

    func update(_ text: String) { alert.messageText = text }

    func close() {
        guard let window, window.attachedSheet === alert.window else { return }
        window.endSheet(alert.window, returnCode: .abort)
    }
}
