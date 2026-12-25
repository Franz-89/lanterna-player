import AppKit
import LanternaCore

/// The words of the transcript panel and how its lines are measured and drawn: what the view and the tests share.
enum TranscriptWords {
    static func message(_ message: TranscriptMessage) -> String {
        switch message {
        case .text(let text): text
        case .failed(let text, let fail): fail.map { "\(text) — \(SpeechUI.failure($0))" } ?? text
        case .translationFailed(let failure): SpeechUI.text(failure)
        }
    }

    /// What a button is called: the Language one says what is chosen too.
    static func name(_ button: TranscriptButton, spoken: String?) -> String {
        guard button.part == .language else { return button.title }
        return "\(button.title): \(chosen(spoken))"
    }

    static func chosen(_ spoken: String?) -> String {
        spoken.map { SpeechUI.languageName($0) } ?? Strings.text(.speechLanguageAuto)
    }

    /// The words drawn on a button with `room` points for them: the Language one says what it is where that fits,
    /// else only what is chosen.
    static func drawn(_ button: TranscriptButton, spoken: String?, room: CGFloat) -> String {
        let whole = name(button, spoken: spoken)
        guard button.part == .language, width(whole, font: buttonFont) > room else { return whole }
        return chosen(spoken)
    }

    static var textFont: NSFont { .systemFont(ofSize: Theme.fontBody) }
    static var buttonFont: NSFont { .systemFont(ofSize: Theme.fontBody) }

    static func width(_ text: String, font: NSFont) -> CGFloat {
        ceil(NSAttributedString(string: text, attributes: [.font: font]).size().width)
    }

    /// The height of `text` wrapped in `width`, in the font and the line breaking it is drawn with.
    static func height(_ text: String, width: CGFloat) -> CGFloat {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byWordWrapping
        let string = NSAttributedString(string: text, attributes: [.font: textFont, .paragraphStyle: style])
        return ceil(
            string.boundingRect(
                with: CGSize(width: width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin]
            ).height)
    }
}

/// What the core asks the heights of the lines with. It is called while the core is busy: it only measures.
final class TranscriptMeasurer: TextMeasurer {
    func measure(text: String, width: Double) -> Double {
        Double(TranscriptWords.height(text, width: CGFloat(width)))
    }
}
