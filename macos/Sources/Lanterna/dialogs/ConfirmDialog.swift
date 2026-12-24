import AppKit

/// The two answers a confirmation offers.
enum ConfirmButtons: Equatable {
    case okCancel, yesNo
    /// The speech download: "Download" and "Cancel".
    case download
    /// The offer to translate the subtitles: "Yes, translate" and "No".
    case translate
    /// The offer to play an Insta360 original instead of the preview that was opened.
    case fullResolution

    /// The default (first) button, the one that agrees, then the other. The words are the ones of the Windows dialog.
    var labels: (agree: String, decline: String) {
        switch self {
        case .okCancel: (Strings.text(.dialogOk), Strings.text(.setupCancel))
        case .yesNo: (Strings.text(.settingYes), Strings.text(.settingNo))
        case .download: (Strings.text(.speechDownloadButton), Strings.text(.setupCancel))
        case .translate: (Strings.text(.translateAskYes), Strings.text(.translateAskNo))
        case .fullResolution: (Strings.text(.insta360PlayFull), Strings.text(.insta360KeepPreview))
        }
    }
}

/// A question with two buttons, in the dark look of the app: the native alert, forced to the dark appearance so that
/// it never shows as a light box over the dark window. The same texts and buttons as the Windows confirmation window.
enum ConfirmDialog {
    /// The alert for `text`: the application name as title, the text under it, the agreeing button first.
    @MainActor
    static func makeAlert(_ text: String, buttons: ConfirmButtons, link: String? = nil, check: String? = nil) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = Strings.appName
        if let link, let range = text.range(of: link) {
            // The address inside the text opens when clicked.
            let attributed = NSMutableAttributedString(
                string: text, attributes: [.font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize), .foregroundColor: NSColor.labelColor])
            if let url = URL(string: link) { attributed.addAttribute(.link, value: url, range: NSRange(range, in: text)) }
            let field = NSTextField(labelWithAttributedString: attributed)
            field.allowsEditingTextAttributes = true
            field.isSelectable = true
            field.preferredMaxLayoutWidth = 320
            field.frame = NSRect(origin: .zero, size: field.sizeThatFits(NSSize(width: 320, height: CGFloat.greatestFiniteMagnitude)))
            alert.accessoryView = field
        } else {
            alert.informativeText = text
        }
        if let check {
            // The box sits between the text and the buttons, as in the Windows window.
            alert.showsSuppressionButton = true
            alert.suppressionButton?.title = check
        }
        alert.window.appearance = NSAppearance(named: .darkAqua)
        let labels = buttons.labels
        alert.addButton(withTitle: labels.agree).keyEquivalent = "\r"
        alert.addButton(withTitle: labels.decline).keyEquivalent = "\u{1b}"
        return alert
    }

    /// Shows the question and returns whether the user agreed (OK or Yes). Blocks until answered.
    @MainActor
    static func ask(_ text: String, buttons: ConfirmButtons, link: String? = nil) -> Bool {
        makeAlert(text, buttons: buttons, link: link).runModal() == .alertFirstButtonReturn
    }

    /// Shows the question with a check box under the text and returns the answer and the box. Blocks until
    /// answered, or until `abort` is called for the returned alert (the question no longer applies).
    @MainActor
    static func askWithCheck(_ alert: NSAlert) -> (agreed: Bool, checked: Bool) {
        let agreed = alert.runModal() == .alertFirstButtonReturn
        return (agreed, alert.suppressionButton?.state == .on)
    }
}

#if DEBUG
#endif
