import Foundation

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
        max(min(textWidth + 2 * Theme.osdPadX + 12 + iconExtent, Theme.osdW, maxWidth), 1)
    }

    /// Room left for the text inside a pill `width` wide.
    func textWidth(pill width: CGFloat) -> CGFloat { max(width - 2 * Theme.osdPadX - iconExtent, 0) }
}
