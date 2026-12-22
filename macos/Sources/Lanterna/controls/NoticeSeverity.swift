import AppKit

/// How serious an on-screen notice is: the icon beside it, the room the icon takes, how long it stays
/// (`windows/kit/src/theme/notice.rs`). `info` keeps the plain look; the others carry an icon.
enum NoticeSeverity: Equatable {
    /// A setting changed or an action succeeded.
    case info
    /// Something works, but degraded or only in part.
    case warning
    /// An action failed.
    case error

    var hasIcon: Bool { self != .info }

    /// How long a notice of this severity stays at full opacity. Problems are read, not glanced at.
    var hold: TimeInterval { hasIcon ? Theme.osdHoldNotice : Theme.osdHold }

    /// Width taken from the pill by the icon and the gap after it.
    var iconExtent: CGFloat { hasIcon ? Theme.osdIcon + Theme.osdIconGap : 0 }

    /// Width of the notice pill for a text `textWidth` wide, never wider than `Theme.osdW` or `maxWidth`.
    func pillWidth(text textWidth: CGFloat, maxWidth: CGFloat = Theme.osdW) -> CGFloat {
        max(min(textWidth + 2 * Theme.osdPadX + Theme.osdPillSlack + iconExtent, Theme.osdW, maxWidth), 1)
    }

    /// Room left for the text inside a pill `width` wide.
    func textWidth(pill width: CGFloat) -> CGFloat { max(width - 2 * Theme.osdPadX - iconExtent, 0) }
}

/// How a notice wider than its room wraps: onto up to `maxLines` lines, the pill growing by one line height for each
/// further line (`windows/kit/src/theme/notice.rs`, `linux/src/controls/notice.rs`).
enum NoticeLayout {
    /// Most lines a notice wraps onto; the text past them ends in an ellipsis.
    static let maxLines = 3
    /// Height of one line of notice text, with room for tall scripts.
    static let lineHeight: CGFloat = 24

    /// Height of a pill whose text takes `lines` lines (at least one, at most `maxLines`): one line gives exactly
    /// `Theme.osdPillH`.
    static func pillHeight(lines: Int) -> CGFloat {
        Theme.osdPillH + lineHeight * CGFloat(min(max(lines, 1), maxLines) - 1)
    }

    /// How much taller than the one-line pill it is: how far the line below it moves.
    static func extraHeight(lines: Int) -> CGFloat { pillHeight(lines: lines) - Theme.osdPillH }

    /// Top of the text block inside a pill of `lines` lines: the room above it is the room below it.
    static func textTop(lines: Int) -> CGFloat {
        let lines = min(max(lines, 1), maxLines)
        return (pillHeight(lines: lines) - lineHeight * CGFloat(lines)) / 2
    }

    /// What a text field takes from its width before drawing the text: 2 pt on each side (a line of exactly the
    /// field's width is wrapped).
    static let cellInset: CGFloat = 4

    /// The lines `text` takes in `width`, from 1 to `maxLines`. Words wrap; a word too long for the line breaks.
    static func lineCount(_ text: String, font: NSFont, width: CGFloat) -> Int {
        guard width > 0, ceil(NSAttributedString(string: text, attributes: [.font: font]).size().width) > width else { return 1 }
        let storage = NSTextStorage(string: text, attributes: [.font: font])
        let container = NSTextContainer(size: NSSize(width: width, height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        let manager = NSLayoutManager()
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        var lines = 0
        manager.enumerateLineFragments(forGlyphRange: manager.glyphRange(for: container)) { _, _, _, _, _ in lines += 1 }
        return min(max(lines, 1), maxLines)
    }
}
